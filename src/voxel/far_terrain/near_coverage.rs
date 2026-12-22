//! Incremental column ownership and a short-held mailbox between app worlds.
//!
//! A visible, GPU-ready LOD owns its column. Otherwise every Real slot in the
//! world's vertical range must be empty or GPU-ready. Real-chunk frustum
//! visibility does not revoke ownership. Incomplete columns stay with the far
//! terrain while uploads, remeshing, and pipeline compilation finish.
use super::*;
use crate::voxel::{ChunkMaterials, PendingChunkMesh, WaterMesh};
use bevy::ecs::system::SystemParam;
use bevy::render::{render_resource::CachedRenderPipelineId, view::RetainedViewEntity};

#[cfg(feature = "tracy")]
struct WorkProfile {
    since: std::time::Instant,
    frames: usize,
    total: usize,
    max: usize,
}
#[cfg(feature = "tracy")]
impl Default for WorkProfile {
    fn default() -> Self {
        Self {
            since: std::time::Instant::now(),
            frames: 0,
            total: 0,
            max: 0,
        }
    }
}
#[cfg(feature = "tracy")]
impl WorkProfile {
    fn record(&mut self, stage: &str, processed: usize, population: usize) {
        self.frames += 1;
        self.total += processed;
        self.max = self.max.max(processed);
        if self.since.elapsed().as_secs_f32() >= 1.0 {
            info!("PROFILE near_work: stage={} frames={} processed={} mean_per_frame={:.2} max_per_frame={} population={}", stage, self.frames, self.total, self.total as f64 / self.frames as f64, self.max, population);
            *self = Self::default();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drawable {
    entity: Entity,
    mesh: AssetId<Mesh>,
    material: AssetId<ChunkMaterial>,
    // Distinguishes replacement, in-place asset edits, and A -> B -> A changes.
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Real(IVec3),
    Lod(IVec2),
}
impl Slot {
    fn column(self) -> IVec2 {
        match self {
            Self::Real(pos) => pos.xz(),
            Self::Lod(pos) => pos,
        }
    }
}

struct Member {
    slot: Slot,
    drawable: Option<Drawable>,
    empty: bool,
    hidden: bool,
    ready: bool,
}

#[derive(Default)]
struct Mailbox {
    requests: VecDeque<(u64, Vec<Request>)>,
    results: VecDeque<Vec<(Drawable, bool)>>,
    swaps: VecDeque<Vec<MeshSwap>>,
}
impl Mailbox {
    fn take_requests(&mut self, epoch: u64) -> Vec<Vec<Request>> {
        let mut batches = Vec::new();
        while self
            .requests
            .front()
            .is_some_and(|(serial, _)| *serial <= epoch)
        {
            batches.push(self.requests.pop_front().unwrap().1);
        }
        batches
    }
}

#[derive(Clone, Copy)]
enum Request {
    Reset,
    Remove(Entity),
    Upsert(Drawable),
    Stage(MeshSwap),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MeshSwap {
    previous: Drawable,
    mesh: AssetId<Mesh>,
    water: Option<AssetId<Mesh>>,
}

#[derive(Resource, Clone, Default, ExtractResource)]
pub(super) struct RequestEpoch(u64);

#[derive(Resource, Clone, Default)]
pub(super) struct NearReadiness(Arc<Mutex<Mailbox>>);

#[derive(Resource, Default)]
pub(super) struct NearState {
    members: HashMap<Entity, Member>,
    columns: HashMap<IVec2, HashSet<Entity>>,
    owned: HashSet<IVec2>,
    revision: u64,
    initialized: bool,
    #[cfg(feature = "tracy")]
    membership_profile: WorkProfile,
    #[cfg(feature = "tracy")]
    columns_profile: WorkProfile,
    mesh_users: HashMap<AssetId<Mesh>, HashSet<Entity>>,
    material_users: HashMap<AssetId<ChunkMaterial>, HashSet<Entity>>,
}
impl NearState {
    pub(super) fn reset(&mut self, readiness: &NearReadiness, epoch: &mut RequestEpoch) {
        // Keep revision monotonic, including across world changes.
        let revision = self.revision;
        *self = Self {
            revision,
            ..default()
        };
        let mut mailbox = readiness.0.lock().unwrap();
        epoch.0 += 1;
        mailbox.requests.push_back((epoch.0, vec![Request::Reset]));
        mailbox.results.clear();
        mailbox.swaps.clear();
    }

    fn insert(
        &mut self,
        entity: Entity,
        slot: Slot,
        dirty: &mut HashSet<IVec2>,
        changed: &mut HashSet<Entity>,
    ) {
        self.columns
            .entry(slot.column())
            .or_default()
            .insert(entity);
        self.members.insert(
            entity,
            Member {
                slot,
                drawable: None,
                empty: false,
                hidden: false,
                ready: false,
            },
        );
        dirty.insert(slot.column());
        changed.insert(entity);
    }

    fn remove(&mut self, entity: Entity, dirty: &mut HashSet<IVec2>, requests: &mut Vec<Request>) {
        if let Some(member) = self.members.remove(&entity) {
            if let Some(d) = member.drawable {
                remove_user(&mut self.mesh_users, d.mesh, entity);
                remove_user(&mut self.material_users, d.material, entity);
            }
            let column = member.slot.column();
            dirty.insert(column);
            if let Some(members) = self.columns.get_mut(&column) {
                members.remove(&entity);
                if members.is_empty() {
                    self.columns.remove(&column);
                }
            }
            requests.push(Request::Remove(entity));
        }
    }

    fn apply_result(&mut self, drawable: Drawable, ready: bool, dirty: &mut HashSet<IVec2>) {
        if let Some(member) = self.members.get_mut(&drawable.entity) {
            // Ignore late results for old meshes/materials/revisions.
            if member.drawable == Some(drawable) && member.ready != ready {
                member.ready = ready;
                dirty.insert(member.slot.column());
            }
        }
    }

    fn column_is_owned(&self, column: IVec2, required_real: usize) -> bool {
        let Some(entities) = self.columns.get(&column) else {
            return false;
        };
        let mut real = 0;
        for entity in entities {
            let member = &self.members[entity];
            match member.slot {
                Slot::Lod(_) if member.ready && !member.hidden => return true,
                Slot::Real(_) if member.empty || member.ready => real += 1,
                _ => {}
            }
        }
        real == required_real
    }
}

fn remove_user<K: Eq + std::hash::Hash>(
    users: &mut HashMap<K, HashSet<Entity>>,
    key: K,
    entity: Entity,
) {
    if let Some(entities) = users.get_mut(&key) {
        entities.remove(&entity);
        if entities.is_empty() {
            users.remove(&key);
        }
    }
}

#[derive(SystemParam)]
pub(super) struct Changes<'w, 's> {
    drawables: Query<
        'w,
        's,
        (
            Option<&'static Mesh3d>,
            Option<&'static MeshMaterial3d<ChunkMaterial>>,
            Option<&'static Visibility>,
            Has<EmptyChunk>,
        ),
        Without<FarTile>,
    >,
    changed_meshes: Query<
        'w,
        's,
        Entity,
        Or<(
            Changed<Mesh3d>,
            Changed<MeshMaterial3d<ChunkMaterial>>,
            Added<EmptyChunk>,
        )>,
    >,
    // Real-chunk frustum visibility does not affect ownership.
    changed_visibility: Query<
        'w,
        's,
        Entity,
        (
            Without<FarTile>,
            Or<(
                Added<Visibility>,
                (With<crate::voxel::LodChunk>, Changed<Visibility>),
            )>,
        ),
    >,
    removed_meshes: RemovedComponents<'w, 's, Mesh3d>,
    removed_materials: RemovedComponents<'w, 's, MeshMaterial3d<ChunkMaterial>>,
    removed_visibility: RemovedComponents<'w, 's, Visibility>,
    removed_empty: RemovedComponents<'w, 's, EmptyChunk>,
    mesh_events: MessageReader<'w, 's, AssetEvent<Mesh>>,
    material_events: MessageReader<'w, 's, AssetEvent<ChunkMaterial>>,
    changed_pending: Query<'w, 's, Entity, Changed<PendingChunkMesh>>,
    pending: Query<'w, 's, &'static PendingChunkMesh>,
    children: Query<'w, 's, &'static Children>,
    water_children: Query<'w, 's, (), With<WaterMesh>>,
    chunk_materials: Option<Res<'w, ChunkMaterials>>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_near_coverage(
    mut commands: Commands,
    mut coverage: ResMut<NearCoverage>,
    readiness: Res<NearReadiness>,
    mut state: ResMut<NearState>,
    mut epoch: ResMut<RequestEpoch>,
    mut column_lods: ResMut<ColumnLods>,
    mut chunk_map: ResMut<ChunkMap>,
    world_kind: Res<WorldKind>,
    far: Res<FarTiles>,
    mut changes: Changes,
    mut visibility: Query<&mut Visibility, (With<FarTile>, Without<MeshMaterial3d<ChunkMaterial>>)>,
) {
    let (results, swaps) = {
        #[cfg(feature = "tracy")]
        let _wait = info_span!("near_coverage_lock_wait").entered();
        let mut mailbox = readiness.0.lock().unwrap();
        (
            std::mem::take(&mut mailbox.results),
            std::mem::take(&mut mailbox.swaps),
        )
    };
    #[cfg(feature = "tracy")]
    let work = info_span!("near_coverage_ownership_build").entered();
    let mut dirty = HashSet::new();
    let mut changed = HashSet::new();
    let mut requests = Vec::new();
    let y_range = real_chunk_y_range(*world_kind);

    let real_changes = chunk_map.chunks.take_changes();
    let lod_changes = column_lods.columns.take_changes();
    #[cfg(feature = "tracy")]
    let mut membership_count = real_changes.len() + lod_changes.len();
    if !state.initialized || world_kind.is_changed() {
        #[cfg(feature = "tracy")]
        let _sync = info_span!("near_coverage_membership_sync").entered();
        let desired: HashMap<_, _> = chunk_map
            .chunks
            .iter()
            .filter(|(pos, _)| y_range.contains(&pos.y))
            .map(|(pos, entity)| (*entity, Slot::Real(*pos)))
            .chain(
                column_lods
                    .columns
                    .iter()
                    .map(|(pos, entity)| (*entity, Slot::Lod(*pos))),
            )
            .collect();
        #[cfg(feature = "tracy")]
        {
            membership_count = desired.len();
        }
        let removed: Vec<_> = state
            .members
            .iter()
            .filter(|(entity, member)| desired.get(entity) != Some(&member.slot))
            .map(|(entity, _)| *entity)
            .collect();
        for entity in removed {
            state.remove(entity, &mut dirty, &mut requests);
        }
        for (entity, slot) in desired {
            if !state.members.contains_key(&entity) {
                state.insert(entity, slot, &mut dirty, &mut changed);
            }
        }
        dirty.extend(state.columns.keys().copied());
        state.initialized = true;
    } else {
        for (pos, old, new) in real_changes {
            if !y_range.contains(&pos.y) {
                continue;
            }
            if let Some(entity) = old {
                state.remove(entity, &mut dirty, &mut requests);
            }
            if let Some(entity) = new {
                state.insert(entity, Slot::Real(pos), &mut dirty, &mut changed);
            }
        }
        for (pos, old, new) in lod_changes {
            if let Some(entity) = old {
                state.remove(entity, &mut dirty, &mut requests);
            }
            if let Some(entity) = new {
                state.insert(entity, Slot::Lod(pos), &mut dirty, &mut changed);
            }
        }
    }
    changed.extend(changes.changed_meshes.iter());
    changed.extend(changes.changed_visibility.iter());
    changed.extend(changes.removed_meshes.read());
    changed.extend(changes.removed_materials.read());
    changed.extend(changes.removed_visibility.read());
    changed.extend(changes.removed_empty.read());

    let mesh_edits: HashSet<_> = changes
        .mesh_events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Modified { id } | AssetEvent::Removed { id } => Some(*id),
            _ => None,
        })
        .collect();
    let material_edits: HashSet<_> = changes
        .material_events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Modified { id } | AssetEvent::Removed { id } => Some(*id),
            _ => None,
        })
        .collect();
    let mut invalidated: HashSet<Entity> = HashSet::new();
    for id in mesh_edits {
        if let Some(users) = state.mesh_users.get(&id) {
            invalidated.extend(users);
        }
    }
    for id in material_edits {
        if let Some(users) = state.material_users.get(&id) {
            invalidated.extend(users);
        }
    }
    changed.extend(invalidated.iter().copied());
    let mut stage_entities: HashSet<_> = changes.changed_pending.iter().collect();
    for entity in changed {
        stage_entities.insert(entity);
        if !state.members.contains_key(&entity) {
            continue;
        }
        let (mesh, material, hidden, empty) = changes
            .drawables
            .get(entity)
            .map(|(mesh, mat, vis, empty)| {
                (
                    mesh.filter(|_| vis.is_some()).map(|m| m.id()),
                    mat.map(|m| m.id()),
                    vis.is_none_or(|v| *v == Visibility::Hidden),
                    empty,
                )
            })
            .unwrap_or((None, None, true, false));
        let ids = if empty { None } else { mesh.zip(material) };
        let previous = state.members[&entity].drawable;
        let replace =
            previous.map(|d| (d.mesh, d.material)) != ids || invalidated.contains(&entity);
        let next = if replace {
            state.revision += 1;
            ids.map(|(mesh, material)| Drawable {
                entity,
                mesh,
                material,
                revision: state.revision,
            })
        } else {
            previous
        };
        if replace {
            if let Some(d) = previous {
                remove_user(&mut state.mesh_users, d.mesh, entity);
                remove_user(&mut state.material_users, d.material, entity);
            }
            if let Some(d) = next {
                state.mesh_users.entry(d.mesh).or_default().insert(entity);
                state
                    .material_users
                    .entry(d.material)
                    .or_default()
                    .insert(entity);
            }
        }
        let member = state.members.get_mut(&entity).unwrap();
        if member.empty != empty || member.hidden != hidden || replace {
            dirty.insert(member.slot.column());
        }
        member.empty = empty;
        member.hidden = hidden;
        if replace {
            member.drawable = next;
            member.ready = false;
            requests.push(next.map_or(Request::Remove(entity), Request::Upsert));
        }
    }
    for batch in results {
        for (drawable, ready) in batch {
            state.apply_result(drawable, ready, &mut dirty);
            stage_entities.insert(drawable.entity);
        }
    }
    let mut committed = HashSet::new();
    for batch in swaps {
        for swap in batch {
            let entity = swap.previous.entity;
            stage_entities.insert(entity);
            let Ok(pending) = changes.pending.get(entity) else {
                continue;
            };
            if pending.mesh.id() != swap.mesh
                || pending.water.as_ref().map(|m| m.id()) != swap.water
            {
                continue;
            }
            let Some(member) = state.members.get(&entity) else {
                continue;
            };
            if member.drawable != Some(swap.previous) || !member.ready {
                continue;
            }
            if pending.water.is_some() && changes.chunk_materials.is_none() {
                continue;
            }
            // The renderer approved identical vertex layout/pipeline keys. Keep
            // ownership while switching handles; do not expose unedited far terrain.
            state.revision += 1;
            let next = Drawable {
                mesh: swap.mesh,
                revision: state.revision,
                ..swap.previous
            };
            remove_user(&mut state.mesh_users, swap.previous.mesh, entity);
            state
                .mesh_users
                .entry(next.mesh)
                .or_default()
                .insert(entity);
            state.members.get_mut(&entity).unwrap().drawable = Some(next);
            commands
                .entity(entity)
                .insert(Mesh3d(pending.mesh.clone()))
                .remove::<PendingChunkMesh>();
            if let Ok(children) = changes.children.get(entity) {
                for child in children.iter() {
                    if changes.water_children.contains(child) {
                        commands.entity(child).despawn();
                    }
                }
            }
            if let Some(water) = &pending.water {
                commands.entity(entity).with_child((
                    WaterMesh,
                    Mesh3d(water.clone()),
                    MeshMaterial3d(changes.chunk_materials.as_ref().unwrap().water_handle()),
                    Transform::default(),
                ));
            }
            requests.push(Request::Upsert(next));
            committed.insert(entity);
        }
    }
    for entity in stage_entities {
        if committed.contains(&entity) {
            continue;
        }
        let Ok(pending) = changes.pending.get(entity) else {
            continue;
        };
        if let Some(previous) = state.members.get(&entity).and_then(|m| m.drawable) {
            requests.push(Request::Stage(MeshSwap {
                previous,
                mesh: pending.mesh.id(),
                water: pending.water.as_ref().map(|m| m.id()),
            }));
        }
    }
    if !requests.is_empty() {
        // O(1) batch handoff; no entity scanning or readiness computation under lock.
        epoch.0 += 1;
        readiness
            .0
            .lock()
            .unwrap()
            .requests
            .push_back((epoch.0, requests));
    }
    #[cfg(feature = "tracy")]
    {
        let members = state.members.len();
        let columns = state.columns.len();
        state
            .membership_profile
            .record("membership_records", membership_count, members);
        state
            .columns_profile
            .record("ownership_columns", dirty.len(), columns);
    }
    let mut ownership_changed = false;
    for column in dirty {
        if state.column_is_owned(column, y_range.clone().count()) {
            ownership_changed |= state.owned.insert(column);
        } else {
            ownership_changed |= state.owned.remove(&column);
        }
    }
    #[cfg(feature = "tracy")]
    drop(work);
    #[cfg(feature = "tracy")]
    let _mask = info_span!("near_coverage_mask_and_visibility").entered();
    if ownership_changed {
        let mut texels = vec![NOT_NEAR; (MASK_SIZE * MASK_SIZE) as usize];
        for &column in &state.owned {
            texels[mask_index(column)] = column;
        }
        if coverage.texels != texels {
            coverage.texels = texels;
            coverage.generation += 1;
        }
    }
    // New far tiles can become live even if column ownership did not change.
    for (key, tile) in &far.tiles {
        if key.level != 0 || !tile.is_live {
            continue;
        }
        let first = key.idx * LEVEL0_TILE_CHUNKS;
        let fully_near = (0..LEVEL0_TILE_CHUNKS * LEVEL0_TILE_CHUNKS).all(|i| {
            state
                .owned
                .contains(&(first + IVec2::new(i % LEVEL0_TILE_CHUNKS, i / LEVEL0_TILE_CHUNKS)))
        });
        let wanted = if fully_near {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        if let Ok(mut current) = visibility.get_mut(tile.entity) {
            if *current != wanted {
                *current = wanted;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ViewEntry {
    tick: u32,
    pipeline: CachedRenderPipelineId,
    material: AssetId<ChunkMaterial>,
    compiled: bool,
    seen: u64,
}
#[derive(Default)]
struct ViewState {
    entries: HashMap<Entity, ViewEntry>,
    compiled: HashMap<AssetId<ChunkMaterial>, usize>,
}
impl ViewState {
    fn witness(
        &mut self,
        material: AssetId<ChunkMaterial>,
        add: bool,
        changed: &mut HashSet<AssetId<ChunkMaterial>>,
    ) {
        if add {
            let count = self.compiled.entry(material).or_default();
            if *count == 0 {
                changed.insert(material);
            }
            *count += 1;
        } else if let Some(count) = self.compiled.get_mut(&material) {
            *count -= 1;
            if *count == 0 {
                self.compiled.remove(&material);
                changed.insert(material);
            }
        }
    }
}

/// Collected before Bevy consumes ExtractedAssets during GPU preparation.
#[derive(Resource, Default)]
pub(super) struct MeshChanges(Vec<AssetId<Mesh>>);
pub(super) fn collect_near_mesh_changes(
    extracted: Res<bevy::render::render_asset::ExtractedAssets<RenderMesh>>,
    mut changes: ResMut<MeshChanges>,
) {
    changes.0.clear();
    changes.0.extend(
        extracted
            .added
            .iter()
            .chain(&extracted.modified)
            .chain(&extracted.removed)
            .copied(),
    );
}

#[derive(Default)]
pub(super) struct RenderState {
    candidates: HashMap<Entity, Drawable>,
    reported: HashMap<Entity, (Drawable, bool)>,
    views: HashMap<RetainedViewEntity, ViewState>,
    pipelines: HashMap<CachedRenderPipelineId, bool>,
    materials: HashMap<AssetId<ChunkMaterial>, bool>,
    mesh_users: HashMap<AssetId<Mesh>, HashSet<Entity>>,
    material_users: HashMap<AssetId<ChunkMaterial>, HashSet<Entity>>,
    dirty: HashSet<Entity>,
    pending: HashSet<Entity>,
    view_generation: u64,
    staged: HashMap<Entity, MeshSwap>,
    #[cfg(feature = "tracy")]
    validation_profile: WorkProfile,
}
impl RenderState {
    fn remove(&mut self, entity: Entity) {
        if let Some(old) = self.candidates.remove(&entity) {
            remove_user(&mut self.mesh_users, old.mesh, entity);
            remove_user(&mut self.material_users, old.material, entity);
            if !self.material_users.contains_key(&old.material) {
                self.materials.remove(&old.material);
            }
        }
        self.reported.remove(&entity);
        self.staged.remove(&entity);
        self.pending.remove(&entity);
        self.dirty.remove(&entity);
    }
    fn upsert(&mut self, drawable: Drawable) {
        self.remove(drawable.entity);
        self.candidates.insert(drawable.entity, drawable);
        self.mesh_users
            .entry(drawable.mesh)
            .or_default()
            .insert(drawable.entity);
        self.material_users
            .entry(drawable.material)
            .or_default()
            .insert(drawable.entity);
        self.materials.entry(drawable.material).or_insert(false);
        self.dirty.insert(drawable.entity);
    }
    fn refresh_views(
        &mut self,
        views: &SpecializedMaterialPipelineCache,
        is_pipeline_ready: impl Fn(CachedRenderPipelineId) -> bool,
        force: bool,
    ) -> bool {
        self.view_generation += 1;
        let generation = self.view_generation;
        let old_len = self.views.len();
        self.views.retain(|id, _| views.contains_key(id));
        let mut all_dirty = force || old_len != self.views.len();
        let mut changed = all_dirty;
        let mut fallback_changed = HashSet::new();
        self.pipelines.clear();
        for (id, view) in views.iter() {
            all_dirty |= !self.views.contains_key(id);
            let cached = self.views.entry(*id).or_default();
            for (entity, (tick, pipeline)) in view.iter() {
                let entity = entity.id();
                let Some(drawable) = self.candidates.get(&entity) else {
                    continue;
                };
                let compiled = *self
                    .pipelines
                    .entry(*pipeline)
                    .or_insert_with(|| is_pipeline_ready(*pipeline));
                let next = ViewEntry {
                    tick: tick.get(),
                    pipeline: *pipeline,
                    compiled,
                    material: drawable.material,
                    seen: generation,
                };
                let previous = cached.entries.get(&entity).copied();
                if previous.is_none_or(|old| {
                    old.tick != next.tick
                        || old.pipeline != next.pipeline
                        || old.compiled != next.compiled
                        || old.material != next.material
                }) {
                    changed = true;
                    self.dirty.insert(entity);
                    if previous.map(|old| (old.material, old.compiled))
                        != Some((next.material, next.compiled))
                    {
                        if let Some(old) = previous.filter(|old| old.compiled) {
                            cached.witness(old.material, false, &mut fallback_changed);
                        }
                        if compiled {
                            cached.witness(next.material, true, &mut fallback_changed);
                        }
                    }
                }
                cached.entries.insert(entity, next);
            }
            let removed: Vec<_> = cached
                .entries
                .iter()
                .filter(|(_, entry)| entry.seen != generation)
                .map(|(entity, _)| *entity)
                .collect();
            for entity in removed {
                let old = cached.entries.remove(&entity).unwrap();
                if old.compiled {
                    cached.witness(old.material, false, &mut fallback_changed);
                }
                self.dirty.insert(entity);
                changed = true;
            }
        }
        if all_dirty {
            self.dirty.extend(self.candidates.keys().copied());
        }
        for material in fallback_changed {
            if let Some(entities) = self.material_users.get(&material) {
                self.dirty.extend(entities);
            }
        }
        changed || all_dirty
    }
    fn pipeline_ready(&self, drawable: &Drawable) -> bool {
        !self.views.is_empty()
            && self.views.values().all(|view| {
                view.entries.get(&drawable.entity).map_or_else(
                    || view.compiled.contains_key(&drawable.material),
                    |entry| entry.compiled,
                )
            })
    }
}

pub(super) fn mark_ready_near_entities(
    readiness: Res<NearReadiness>,
    meshes: Res<RenderAssets<RenderMesh>>,
    materials: Res<ErasedRenderAssets<PreparedMaterial>>,
    views: Res<SpecializedMaterialPipelineCache>,
    pipelines: Res<PipelineCache>,
    mut state: Local<RenderState>,
    epoch: Res<RequestEpoch>,
    mesh_changes: Res<MeshChanges>,
    allocator: Res<bevy::render::mesh::allocator::MeshAllocator>,
) {
    let requests = {
        #[cfg(feature = "tracy")]
        let _wait = info_span!("near_render_lock_wait").entered();
        readiness.0.lock().unwrap().take_requests(epoch.0)
    };
    #[cfg(feature = "tracy")]
    let _work = info_span!("near_render_readiness_work").entered();
    for batch in requests {
        for request in batch {
            match request {
                Request::Reset => *state = RenderState::default(),
                Request::Remove(entity) => state.remove(entity),
                Request::Upsert(drawable) => state.upsert(drawable),
                Request::Stage(swap) => {
                    state.staged.insert(swap.previous.entity, swap);
                }
            }
        }
    }
    state.refresh_views(
        &views,
        |id| pipelines.get_render_pipeline(id).is_some(),
        false,
    );
    {
        let RenderState {
            materials: statuses,
            material_users,
            mesh_users,
            dirty,
            pending,
            ..
        } = &mut *state;
        for (id, was_ready) in statuses {
            let ready = materials.get(*id).is_some();
            if ready != *was_ready {
                if let Some(users) = material_users.get(id) {
                    dirty.extend(users);
                }
                *was_ready = ready;
            }
        }
        for id in &mesh_changes.0 {
            if let Some(users) = mesh_users.get(id) {
                dirty.extend(users);
            }
        }
        dirty.extend(pending.iter().copied());
    }
    let mut results = Vec::new();
    #[cfg(feature = "tracy")]
    let mut validated = 0;
    if !state.dirty.is_empty() {
        #[cfg(feature = "tracy")]
        let _validate = info_span!("near_render_revalidate").entered();
        let dirty = std::mem::take(&mut state.dirty);
        for entity in dirty {
            let Some(d) = state.candidates.get(&entity).copied() else {
                continue;
            };
            #[cfg(feature = "tracy")]
            {
                validated += 1;
            }
            let ready = state.pipeline_ready(&d)
                && state.materials.get(&d.material) == Some(&true)
                && mesh_prepared(d.mesh, &meshes, &allocator);
            if state.reported.get(&entity) != Some(&(d, ready)) {
                results.push((d, ready));
                state.reported.insert(entity, (d, ready));
            }
            if ready {
                state.pending.remove(&entity);
            } else {
                state.pending.insert(entity);
            }
        }
    }
    #[cfg(feature = "tracy")]
    {
        let candidates = state.candidates.len();
        state
            .validation_profile
            .record("render_entities", validated, candidates);
    }
    let prepared: Vec<_> = state
        .staged
        .values()
        .filter(|swap| {
            if state.reported.get(&swap.previous.entity) != Some(&(swap.previous, true)) {
                return false;
            }
            let (Some(old), Some(new)) = (meshes.get(swap.previous.mesh), meshes.get(swap.mesh))
            else {
                return false;
            };
            old.layout == new.layout
                && old.key_bits.bits() == new.key_bits.bits()
                && mesh_prepared(swap.mesh, &meshes, &allocator)
                && swap
                    .water
                    .is_none_or(|id| mesh_prepared(id, &meshes, &allocator))
        })
        .copied()
        .collect();
    for swap in &prepared {
        state.staged.remove(&swap.previous.entity);
    }
    if !results.is_empty() || !prepared.is_empty() {
        let mut mailbox = readiness.0.lock().unwrap();
        if !results.is_empty() {
            mailbox.results.push_back(results);
        }
        if !prepared.is_empty() {
            mailbox.swaps.push_back(prepared);
        }
    }
}

fn mesh_prepared(
    id: AssetId<Mesh>,
    meshes: &RenderAssets<RenderMesh>,
    allocator: &bevy::render::mesh::allocator::MeshAllocator,
) -> bool {
    let Some(mesh) = meshes.get(id) else {
        return false;
    };
    if mesh.vertex_count == 0
        || matches!(
            mesh.buffer_info,
            bevy::render::mesh::RenderMeshBufferInfo::Indexed { count: 0, .. }
        )
    {
        return true;
    }
    allocator.mesh_vertex_slice(&id).is_some()
        && (!mesh.indexed() || allocator.mesh_index_slice(&id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::{component::Tick, system::RunSystemOnce};

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<NearState>()
            .init_resource::<NearReadiness>()
            .init_resource::<RequestEpoch>()
            .init_resource::<ColumnLods>()
            .insert_resource(ChunkMap { chunks: default() })
            .init_resource::<WorldKind>()
            .init_resource::<FarTiles>()
            .init_resource::<FarReadiness>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ChunkMaterial>>()
            .add_message::<AssetEvent<Mesh>>()
            .add_message::<AssetEvent<ChunkMaterial>>()
            .insert_resource(NearCoverage {
                texels: vec![NOT_NEAR; (MASK_SIZE * MASK_SIZE) as usize],
                generation: 0,
                image: default(),
            })
            .add_systems(Update, update_near_coverage);
        app
    }

    fn mesh(app: &mut App) -> Handle<Mesh> {
        app.world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            ))
    }

    fn spawn_lod(app: &mut App, column: IVec2) -> Entity {
        let mesh = mesh(app);
        let entity = app
            .world_mut()
            .spawn((
                Mesh3d(mesh),
                MeshMaterial3d::<ChunkMaterial>(default()),
                Visibility::Inherited,
                crate::voxel::LodChunk::new(
                    IVec3::new(column.x, 0, column.y),
                    crate::voxel::LodLevel::Medium,
                ),
            ))
            .id();
        app.world_mut()
            .resource_mut::<ColumnLods>()
            .columns
            .insert(column, entity);
        entity
    }

    fn confirm(app: &mut App, entity: Entity, ready: bool) -> Drawable {
        let drawable = app.world().resource::<NearState>().members[&entity]
            .drawable
            .unwrap();
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .results
            .push_back(vec![(drawable, ready)]);
        drawable
    }

    fn owned(app: &App, column: IVec2) -> bool {
        app.world().resource::<NearState>().owned.contains(&column)
    }

    #[test]
    fn lod_readiness_visibility_remesh_and_stale_results() {
        let mut app = app();
        let column = IVec2::new(-2, 3);
        let entity = spawn_lod(&mut app, column);
        app.update();
        assert!(!owned(&app, column));
        let old = confirm(&mut app, entity, true);
        app.update();
        assert!(owned(&app, column));
        let generation = app.world().resource::<NearCoverage>().generation;
        let epoch = app.world().resource::<RequestEpoch>().0;
        app.update();
        assert_eq!(
            app.world().resource::<NearCoverage>().generation,
            generation
        );
        assert_eq!(app.world().resource::<RequestEpoch>().0, epoch);
        app.world_mut()
            .entity_mut(entity)
            .insert(Visibility::Hidden);
        app.update();
        assert!(!owned(&app, column));
        app.world_mut()
            .entity_mut(entity)
            .insert(Visibility::Inherited);
        app.update();
        assert!(owned(&app, column));
        let replacement = mesh(&mut app);
        app.world_mut()
            .entity_mut(entity)
            .insert(Mesh3d(replacement));
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .results
            .push_back(vec![(old, true)]);
        app.update();
        assert!(!owned(&app, column));
        confirm(&mut app, entity, true);
        app.update();
        assert!(owned(&app, column));
        app.world_mut()
            .entity_mut(entity)
            .remove::<MeshMaterial3d<ChunkMaterial>>();
        app.update();
        assert!(!owned(&app, column));
        app.world_mut().resource_mut::<ColumnLods>().columns.clear();
        app.update();
        assert!(app.world().resource::<NearState>().members.is_empty());
    }

    #[test]
    fn real_column_requires_every_slot_and_ignores_frustum_visibility() {
        let mut app = app();
        let column = IVec2::new(3, -4);
        let range = real_chunk_y_range(WorldKind::Normal);
        let mut entities = Vec::new();
        for y in range.clone() {
            let entity = app.world_mut().spawn(EmptyChunk).id();
            app.world_mut()
                .resource_mut::<ChunkMap>()
                .chunks
                .insert(IVec3::new(column.x, y, column.y), entity);
            entities.push(entity);
        }
        app.update();
        assert!(owned(&app, column));
        let entity = entities[0];
        let mesh = mesh(&mut app);
        app.world_mut()
            .entity_mut(entity)
            .remove::<EmptyChunk>()
            .insert((
                Mesh3d(mesh),
                MeshMaterial3d::<ChunkMaterial>(default()),
                Visibility::Hidden,
            ));
        app.update();
        assert!(!owned(&app, column));
        confirm(&mut app, entity, true);
        app.update();
        assert!(owned(&app, column));
        // World changes can increase the required vertical range without moving.
        *app.world_mut().resource_mut::<WorldKind>() = WorldKind::Test;
        app.update();
        assert!(!owned(&app, column));
        *app.world_mut().resource_mut::<WorldKind>() = WorldKind::Normal;
        app.update();
        assert!(owned(&app, column));
        app.world_mut().entity_mut(entity).remove::<Visibility>();
        app.update();
        assert!(!owned(&app, column));
        app.world_mut().entity_mut(entity).insert(EmptyChunk);
        app.update();
        assert!(owned(&app, column));
        // Eviction removes ownership before the budgeted entity despawn.
        app.world_mut()
            .resource_mut::<ChunkMap>()
            .chunks
            .remove(&IVec3::new(column.x, *range.start(), column.y));
        app.update();
        assert!(!owned(&app, column));
    }

    #[test]
    fn in_place_asset_edit_invalidates_old_confirmation() {
        let mut app = app();
        let entity = spawn_lod(&mut app, IVec2::ZERO);
        app.update();
        let old = confirm(&mut app, entity, true);
        app.update();
        app.world_mut()
            .write_message(AssetEvent::<Mesh>::Modified { id: old.mesh });
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .results
            .push_back(vec![(old, true)]);
        app.update();
        let new = app.world().resource::<NearState>().members[&entity]
            .drawable
            .unwrap();
        assert_ne!(new.revision, old.revision);
        assert!(!owned(&app, IVec2::ZERO));
        confirm(&mut app, entity, true);
        app.update();
        assert!(owned(&app, IVec2::ZERO));
    }

    #[test]
    fn view_cache_retries_compilation_and_detects_changes() {
        let mut world = World::new();
        let entity = world.spawn_empty().id();
        let camera = world.spawn_empty().id();
        let view_id = RetainedViewEntity::new(camera.into(), None, 0);
        let mut state = RenderState::default();
        state.candidates.insert(
            entity,
            Drawable {
                entity,
                mesh: Handle::<Mesh>::default().id(),
                material: Handle::<ChunkMaterial>::default().id(),
                revision: 1,
            },
        );
        let mut views = SpecializedMaterialPipelineCache::default();
        views.entry(view_id).or_default().insert(
            entity.into(),
            (Tick::new(1), CachedRenderPipelineId::INVALID),
        );
        assert!(state.refresh_views(&views, |_| false, true));
        assert!(!state.refresh_views(&views, |_| false, false));
        assert!(state.refresh_views(&views, |_| true, false)); // compilation completed
        assert!(!state.refresh_views(&views, |_| true, false)); // stable frame
        assert!(state.refresh_views(&views, |_| false, false)); // shader reload
        views.get_mut(&view_id).unwrap().insert(
            entity.into(),
            (Tick::new(2), CachedRenderPipelineId::INVALID),
        );
        assert!(state.refresh_views(&views, |_| false, false));
        views.clear();
        assert!(state.refresh_views(&views, |_| false, false));
        assert!(state.views.is_empty());
        assert!(state.pipelines.is_empty());
    }
    #[test]
    fn mailbox_waits_for_extraction_and_reset_preserves_order() {
        let mut mailbox = Mailbox::default();
        mailbox.requests.push_back((3, vec![Request::Reset]));
        mailbox.requests.push_back((4, vec![Request::Reset]));
        assert!(mailbox.take_requests(2).is_empty());
        assert_eq!(mailbox.take_requests(3).len(), 1);
        assert_eq!(mailbox.requests.len(), 1);
        assert_eq!(mailbox.take_requests(4).len(), 1);
        assert!(mailbox.requests.is_empty());
    }

    #[test]
    fn fallback_never_overrides_an_explicit_uncompiled_pipeline() {
        let mut world = World::new();
        let entity = world.spawn_empty().id();
        let view_id = RetainedViewEntity::new(world.spawn_empty().id().into(), None, 0);
        let drawable = Drawable {
            entity,
            mesh: Handle::<Mesh>::default().id(),
            material: Handle::<ChunkMaterial>::default().id(),
            revision: 1,
        };
        let mut state = RenderState::default();
        assert!(!state.pipeline_ready(&drawable));
        state
            .views
            .entry(view_id)
            .or_default()
            .compiled
            .insert(drawable.material, 1);
        assert!(state.pipeline_ready(&drawable));
        state.views.get_mut(&view_id).unwrap().entries.insert(
            entity,
            ViewEntry {
                tick: 1,
                pipeline: CachedRenderPipelineId::INVALID,
                material: drawable.material,
                compiled: false,
                seen: 1,
            },
        );
        assert!(!state.pipeline_ready(&drawable));
        state
            .views
            .get_mut(&view_id)
            .unwrap()
            .entries
            .get_mut(&entity)
            .unwrap()
            .compiled = true;
        assert!(state.pipeline_ready(&drawable));
        let other_view = RetainedViewEntity::new(world.spawn_empty().id().into(), None, 0);
        state.views.entry(other_view).or_default();
        assert!(!state.pipeline_ready(&drawable));
    }

    #[test]
    fn new_far_tile_obeys_existing_ownership_and_returns_when_lod_hides() {
        let mut app = app();
        let mut lods = Vec::new();
        for z in 0..LEVEL0_TILE_CHUNKS {
            for x in 0..LEVEL0_TILE_CHUNKS {
                lods.push(spawn_lod(&mut app, IVec2::new(x, z)));
            }
        }
        app.update();
        for &entity in &lods {
            confirm(&mut app, entity, true);
        }
        app.update();
        let generation = app.world().resource::<NearCoverage>().generation;
        let tile = app.world_mut().spawn((FarTile, Visibility::Inherited)).id();
        app.world_mut().resource_mut::<FarTiles>().tiles.insert(
            TileKey {
                level: 0,
                idx: IVec2::ZERO,
            },
            TileEntry {
                entity: tile,
                material: Handle::<FarTileMaterial>::default().id(),
                is_live: true,
            },
        );
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(tile).unwrap(),
            Visibility::Hidden
        );
        assert_eq!(
            app.world().resource::<NearCoverage>().generation,
            generation
        );
        app.world_mut()
            .entity_mut(lods[0])
            .insert(Visibility::Hidden);
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(tile).unwrap(),
            Visibility::Inherited
        );
        assert_eq!(
            app.world().resource::<NearCoverage>().texels[mask_index(IVec2::ZERO)],
            NOT_NEAR
        );
    }

    #[test]
    fn world_teardown_discards_ownership_and_old_readiness() {
        let mut app = app();
        let entity = spawn_lod(&mut app, IVec2::ZERO);
        app.update();
        let old = confirm(&mut app, entity, true);
        app.update();
        app.world_mut().run_system_once(teardown_far_tiles).unwrap();
        assert!(app.world().resource::<NearState>().members.is_empty());
        assert!(app
            .world()
            .resource::<NearCoverage>()
            .texels
            .iter()
            .all(|p| *p == NOT_NEAR));
        // Reuse the test entity deliberately to exercise the revision guard,
        // even though the game normally despawns it during world teardown.
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .results
            .push_back(vec![(old, true)]);
        app.update();
        assert!(!owned(&app, IVec2::ZERO));
        assert!(
            app.world().resource::<NearState>().members[&entity]
                .drawable
                .unwrap()
                .revision
                > old.revision
        );
    }
    #[test]
    fn streaming_one_column_does_not_reset_existing_ready_members() {
        let mut app = app();
        let entity = spawn_lod(&mut app, IVec2::ZERO);
        app.update();
        let drawable = confirm(&mut app, entity, true);
        app.update();
        let other = spawn_lod(&mut app, IVec2::X);
        app.update();
        assert!(owned(&app, IVec2::ZERO));
        assert_eq!(
            app.world().resource::<NearState>().members[&entity].drawable,
            Some(drawable)
        );
        app.world_mut()
            .resource_mut::<ColumnLods>()
            .columns
            .remove(&IVec2::X);
        app.update();
        assert!(!app
            .world()
            .resource::<NearState>()
            .members
            .contains_key(&other));
        assert!(owned(&app, IVec2::ZERO));
    }

    #[test]
    fn rendering_one_upload_does_not_revalidate_unchanged_candidates() {
        let mut world = World::new();
        let first = world.spawn_empty().id();
        let second = world.spawn_empty().id();
        let camera = RetainedViewEntity::new(world.spawn_empty().id().into(), None, 0);
        let make = |entity| Drawable {
            entity,
            mesh: Handle::<Mesh>::default().id(),
            material: Handle::<ChunkMaterial>::default().id(),
            revision: 1,
        };
        let mut state = RenderState::default();
        let mut views = SpecializedMaterialPipelineCache::default();
        state.upsert(make(first));
        views.entry(camera).or_default().insert(
            first.into(),
            (Tick::new(1), CachedRenderPipelineId::INVALID),
        );
        state.refresh_views(&views, |_| true, false);
        state.dirty.clear();
        state.upsert(make(second));
        views.get_mut(&camera).unwrap().insert(
            second.into(),
            (Tick::new(2), CachedRenderPipelineId::INVALID),
        );
        state.refresh_views(&views, |_| true, false);
        assert_eq!(state.dirty, HashSet::from([second]));
        state.dirty.clear();
        assert!(!state.refresh_views(&views, |_| true, false));
        assert!(state.dirty.is_empty());
        state.remove(second);
        state.refresh_views(&views, |_| true, false);
        assert!(!state.dirty.contains(&first));
        // An entity outside this view may use the remaining material witness.
        state.upsert(make(second));
        views
            .get_mut(&camera)
            .unwrap()
            .remove(&MainEntity::from(second));
        state.refresh_views(&views, |_| true, false);
        assert!(state.pipeline_ready(&make(second)));
        state.dirty.clear();
        state.remove(first);
        state.refresh_views(&views, |_| true, false);
        assert!(state.dirty.contains(&second));
        assert!(!state.pipeline_ready(&make(second)));
    }

    #[test]
    fn dig_waits_for_prepared_replacement_without_exposing_far_terrain() {
        let mut app = app();
        let mut target = None;
        for y in real_chunk_y_range(WorldKind::Normal) {
            let entity = app.world_mut().spawn(EmptyChunk).id();
            app.world_mut()
                .resource_mut::<ChunkMap>()
                .chunks
                .insert(IVec3::new(0, y, 0), entity);
            if y == 0 {
                target = Some(entity);
            }
        }
        let entity = target.unwrap();
        let original = mesh(&mut app);
        app.world_mut()
            .entity_mut(entity)
            .remove::<EmptyChunk>()
            .insert((
                Mesh3d(original.clone()),
                MeshMaterial3d::<ChunkMaterial>(default()),
                Visibility::Inherited,
            ));
        app.update();
        let old = confirm(&mut app, entity, true);
        app.update();
        let mask_generation = app.world().resource::<NearCoverage>().generation;
        let first = mesh(&mut app);
        app.world_mut().entity_mut(entity).insert(PendingChunkMesh {
            mesh: first.clone(),
            water: None,
        });
        app.update();
        assert_eq!(
            app.world().get::<Mesh3d>(entity).unwrap().id(),
            original.id()
        );
        assert!(owned(&app, IVec2::ZERO));
        // A rapid second dig supersedes the first upload before its ack arrives.
        let second = mesh(&mut app);
        app.world_mut().entity_mut(entity).insert(PendingChunkMesh {
            mesh: second.clone(),
            water: None,
        });
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .swaps
            .push_back(vec![MeshSwap {
                previous: old,
                mesh: first.id(),
                water: None,
            }]);
        app.update();
        assert_eq!(
            app.world().get::<Mesh3d>(entity).unwrap().id(),
            original.id()
        );
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .swaps
            .push_back(vec![MeshSwap {
                previous: old,
                mesh: second.id(),
                water: None,
            }]);
        app.update();
        assert_eq!(app.world().get::<Mesh3d>(entity).unwrap().id(), second.id());
        assert!(app.world().get::<PendingChunkMesh>(entity).is_none());
        assert!(owned(&app, IVec2::ZERO));
        app.world()
            .resource::<NearReadiness>()
            .0
            .lock()
            .unwrap()
            .results
            .push_back(vec![(old, false)]);
        app.update();
        assert!(owned(&app, IVec2::ZERO));
        assert_eq!(
            app.world().resource::<NearCoverage>().generation,
            mask_generation
        );
    }
}
