//! Incremental column ownership and a short-held mailbox between app worlds.
//!
//! A visible, GPU-ready LOD owns its column. Otherwise every Real slot in the
//! world's vertical range must be empty or GPU-ready. Real-chunk frustum
//! visibility does not revoke ownership. Incomplete columns stay with the far
//! terrain while uploads, remeshing, and pipeline compilation finish.
use super::*;
use bevy::ecs::system::SystemParam;
use bevy::render::{render_resource::CachedRenderPipelineId, view::RetainedViewEntity};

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
    }

    fn remove(&mut self, entity: Entity, dirty: &mut HashSet<IVec2>, requests: &mut Vec<Request>) {
        if let Some(member) = self.members.remove(&entity) {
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
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_near_coverage(
    mut coverage: ResMut<NearCoverage>,
    readiness: Res<NearReadiness>,
    mut state: ResMut<NearState>,
    mut epoch: ResMut<RequestEpoch>,
    column_lods: Res<ColumnLods>,
    chunk_map: Res<ChunkMap>,
    world_kind: Res<WorldKind>,
    far: Res<FarTiles>,
    mut changes: Changes,
    mut visibility: Query<&mut Visibility, (With<FarTile>, Without<MeshMaterial3d<ChunkMaterial>>)>,
) {
    let results = {
        #[cfg(feature = "tracy")]
        let _wait = info_span!("near_coverage_lock_wait").entered();
        std::mem::take(&mut readiness.0.lock().unwrap().results)
    };
    #[cfg(feature = "tracy")]
    let work = info_span!("near_coverage_ownership_build").entered();
    let mut dirty = HashSet::new();
    let mut changed = HashSet::new();
    let mut requests = Vec::new();
    let y_range = real_chunk_y_range(*world_kind);

    // Reconcile membership only when the authoritative maps change. Streaming
    // still scans the maps, but only affected entities/columns are re-evaluated.
    if !state.initialized
        || chunk_map.is_changed()
        || column_lods.is_changed()
        || world_kind.is_changed()
    {
        #[cfg(feature = "tracy")]
        let _sync = info_span!("near_coverage_membership_sync").entered();
        let desired: HashMap<Entity, Slot> = chunk_map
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
            if state.members.contains_key(&entity) {
                continue;
            }
            state
                .columns
                .entry(slot.column())
                .or_default()
                .insert(entity);
            state.members.insert(
                entity,
                Member {
                    slot,
                    drawable: None,
                    empty: false,
                    hidden: false,
                    ready: false,
                },
            );
            changed.insert(entity);
            dirty.insert(slot.column());
        }
        if world_kind.is_changed() {
            dirty.extend(state.columns.keys().copied());
        }
        state.initialized = true;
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
    let mut invalidated = HashSet::new();
    if !mesh_edits.is_empty() || !material_edits.is_empty() {
        invalidated.extend(state.members.iter().filter_map(|(entity, member)| {
            member
                .drawable
                .filter(|d| mesh_edits.contains(&d.mesh) || material_edits.contains(&d.material))
                .map(|_| *entity)
        }));
        changed.extend(invalidated.iter().copied());
    }
    for entity in changed {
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

// Exact snapshots, not hashes: detecting pipeline invalidation must not depend
// on a fingerprint collision. Stable maps are compared without allocations.
type ViewSnapshot = Vec<(MainEntity, u32, CachedRenderPipelineId)>;
#[derive(Default)]
pub(super) struct RenderState {
    candidates: HashMap<Entity, Drawable>,
    ready: HashMap<Entity, Drawable>,
    views: HashMap<RetainedViewEntity, ViewSnapshot>,
    pipelines: HashMap<CachedRenderPipelineId, bool>,
    materials: HashMap<AssetId<ChunkMaterial>, bool>,
}

impl RenderState {
    fn refresh_views(
        &mut self,
        views: &SpecializedMaterialPipelineCache,
        is_pipeline_ready: impl Fn(CachedRenderPipelineId) -> bool,
        force: bool,
    ) -> bool {
        let Self {
            candidates,
            views: snapshots,
            pipelines: pipeline_states,
            ..
        } = self;
        let old_len = snapshots.len();
        snapshots.retain(|view, _| views.contains_key(view));
        let mut changed = old_len != snapshots.len();
        let mut view_changed = force || changed;
        for (id, view) in views.iter() {
            let entries = || {
                view.iter()
                    .filter(|(entity, _)| candidates.contains_key(&entity.id()))
                    .map(|(entity, (tick, pipeline))| (*entity, tick.get(), *pipeline))
            };
            if !snapshots
                .get(id)
                .is_some_and(|old| old.iter().copied().eq(entries()))
            {
                snapshots.insert(*id, entries().collect());
                view_changed = true;
            }
        }

        if view_changed {
            pipeline_states.clear();
            for snapshot in snapshots.values() {
                for (_, _, pipeline) in snapshot {
                    pipeline_states.entry(*pipeline).or_insert(false);
                }
            }
        }
        for (id, was_ready) in pipeline_states.iter_mut() {
            let is_ready = is_pipeline_ready(*id);
            changed |= *was_ready != is_ready;
            *was_ready = is_ready;
        }
        changed || view_changed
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
) {
    let requests = {
        #[cfg(feature = "tracy")]
        let _wait = info_span!("near_render_lock_wait").entered();
        // Only consume requests whose main-world frame has been extracted.
        readiness.0.lock().unwrap().take_requests(epoch.0)
    };
    #[cfg(feature = "tracy")]
    let _work = info_span!("near_render_readiness_work").entered();
    let candidates_changed = !requests.is_empty();
    let mut changed = candidates_changed || meshes.is_changed();
    for batch in requests {
        for request in batch {
            match request {
                Request::Reset => *state = RenderState::default(),
                Request::Remove(entity) => {
                    state.candidates.remove(&entity);
                    state.ready.remove(&entity);
                }
                Request::Upsert(drawable) => {
                    state.candidates.insert(drawable.entity, drawable);
                }
            }
        }
    }
    changed |= state.refresh_views(
        &views,
        |id| pipelines.get_render_pipeline(id).is_some(),
        candidates_changed,
    );
    if candidates_changed {
        let ids: HashSet<_> = state.candidates.values().map(|d| d.material).collect();
        state.materials.retain(|id, _| ids.contains(id));
        for id in ids {
            state.materials.entry(id).or_insert(false);
        }
    }
    let RenderState {
        candidates,
        ready,
        pipelines: pipeline_states,
        materials: material_states,
        ..
    } = &mut *state;
    for (id, was_ready) in material_states.iter_mut() {
        let is_ready = materials.get(*id).is_some();
        changed |= *was_ready != is_ready;
        *was_ready = is_ready;
    }
    if !changed {
        return;
    }

    #[cfg(feature = "tracy")]
    let _validate = info_span!("near_render_revalidate").entered();

    // Build fallback witnesses only on invalidation, and deduplicate pipeline
    // lookups. An explicit uncompiled entity pipeline still overrides fallback.
    let compiled: Vec<HashSet<AssetId<ChunkMaterial>>> = views
        .values()
        .map(|view| {
            let mut found = HashSet::new();
            for (entity, (_, pipeline)) in view.iter() {
                if let Some(d) = candidates.get(&entity.id()) {
                    if pipeline_states.get(pipeline) == Some(&true) {
                        found.insert(d.material);
                    }
                }
            }
            found
        })
        .collect();
    let mut results = Vec::new();
    for d in candidates.values() {
        let pipeline_ready = drawable_pipeline_ready(d, &views, &compiled, pipeline_states);
        let is_ready = pipeline_ready
            && material_states.get(&d.material) == Some(&true)
            && meshes.get(d.mesh).is_some();
        let was_ready = ready.get(&d.entity) == Some(d);
        if is_ready != was_ready {
            results.push((*d, is_ready));
        }
        if is_ready {
            ready.insert(d.entity, *d);
        } else {
            ready.remove(&d.entity);
        }
    }
    if !results.is_empty() {
        readiness.0.lock().unwrap().results.push_back(results);
    }
}

fn drawable_pipeline_ready(
    drawable: &Drawable,
    views: &SpecializedMaterialPipelineCache,
    compiled: &[HashSet<AssetId<ChunkMaterial>>],
    pipelines: &HashMap<CachedRenderPipelineId, bool>,
) -> bool {
    !views.is_empty()
        && views.values().zip(compiled).all(|(view, fallback)| {
            view.get(&MainEntity::from(drawable.entity)).map_or_else(
                || fallback.contains(&drawable.material),
                |(_, pipeline)| pipelines.get(pipeline) == Some(&true),
            )
        })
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
            .insert_resource(ChunkMap {
                chunks: HashMap::new(),
            })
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
        let mut views = SpecializedMaterialPipelineCache::default();
        let fallback = vec![HashSet::from([drawable.material])];
        let mut pipelines = HashMap::from([(CachedRenderPipelineId::INVALID, false)]);
        assert!(!drawable_pipeline_ready(&drawable, &views, &[], &pipelines));
        views.entry(view_id).or_default();
        assert!(drawable_pipeline_ready(
            &drawable, &views, &fallback, &pipelines
        ));
        views.get_mut(&view_id).unwrap().insert(
            entity.into(),
            (Tick::new(1), CachedRenderPipelineId::INVALID),
        );
        assert!(!drawable_pipeline_ready(
            &drawable, &views, &fallback, &pipelines
        ));
        pipelines.insert(CachedRenderPipelineId::INVALID, true);
        assert!(drawable_pipeline_ready(
            &drawable, &views, &fallback, &pipelines
        ));
        let other_view = RetainedViewEntity::new(world.spawn_empty().id().into(), None, 0);
        views.entry(other_view).or_default();
        assert!(!drawable_pipeline_ready(
            &drawable,
            &views,
            &[HashSet::new(), HashSet::new()],
            &pipelines
        ));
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
}
