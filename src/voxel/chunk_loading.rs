//! Sistema de carga dinámica de chunks
//! Genera y elimina chunks según la posición del jugador
//! Usa generación asíncrona para evitar lag con grandes distancias de renderizado
//! Incluye caché persistente en disco

use crate::{
    core::{BASE_CHUNK_SIZE, SEA_LEVEL_M, VOXEL_SIZE, WorldSeed, WorldKind, is_inside_map},
    physics::{Collider, RigidBody, create_terrain_collider},
    player::Player,
    voxel::{
        BaseChunk, ChunkMap, ChunkMaterial, LodChunk, LodLevel, MeshLayer,
        NeighborBorders, PaletteExtension, TerrainGenerator, VoxelDiffs,
        greedy_mesh_with_borders, mesh_lod_chunk,
    },
};
use bevy::{
    prelude::*, tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};

/// Radio de carga de chunks (en chunks, no metros)
/// Aumentado para incluir chunks LOD distantes
pub const CHUNK_LOAD_RADIUS: i32 = 64;

/// Radio de descarga de chunks (debe ser mayor que LOAD_RADIUS)
pub const CHUNK_UNLOAD_RADIUS: i32 = 70;

/// Máximo de chunks Real en vuelo: generándose, esperando integración o mallándose.
///
/// Acotar lo que está en vuelo, y no lo que se inicia por frame, mantiene ocupados
/// los hilos de fondo sin acumular chunks generados sin mesh. Con 128 o 256 carga
/// antes, pero al caminar hay más frames lentos (ver `docs/benchmark.md`, #77).
pub const MAX_CHUNKS_IN_FLIGHT: usize = 64;

/// Presupuesto de tiempo (ms) para construir LODs por frame: se hacen en el hilo
/// principal.
pub const LOD_BUILD_BUDGET_MS: u64 = 1;

/// Presupuesto de tiempo (ms) para integrar chunks por frame.
///
/// Acota el trabajo síncrono (remallado + collider) por wall-clock en lugar de
/// por conteo fijo. Como cada chunk cuesta distinto, un límite de tiempo evita
/// los picos de frame mucho mejor que "N chunks por frame".
pub const CHUNK_COMPLETION_BUDGET_MS: u64 = 4;

/// Máximo de chunks a eliminar por frame
pub const MAX_CHUNKS_TO_UNLOAD_PER_FRAME: usize = 16;

/// Radio (chunks) dentro del cual una columna tiene chunks Real (voxeles).
pub const REAL_RADIUS: i32 = 32;

/// Radio (chunks) más allá del cual los chunks Real se descargan. Es > `REAL_RADIUS`
/// (hysteresis) para que la frontera Real↔LOD no parpadee al caminar sobre ella.
pub const REAL_KEEP: i32 = 36;

/// Cuánto se BAJA el LOD respecto a la superficie real (metros). Durante el
/// solape de carga el chunk Real (a la altura real) gana el test de profundidad
/// y el LOD queda oculto detrás en vez de hacer z-fighting. A 100 m+ es invisible.
pub const LOD_DROP: f32 = 0.3;

/// Tipo de chunk a generar segun distancia
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkType {
    /// Chunk real con voxeles y colisión (columna cercana).
    Real,

    /// Backdrop LOD por columna (heightmap sin colisión, lejano).
    Lod,
}

impl ChunkType {
    // Determina el tipo de chunk segun la distancia al jugador
    pub fn from_distance(distance_chunks: i32) -> Self {
        if distance_chunks <= REAL_RADIUS {
            ChunkType::Real
        } else {
            ChunkType::Lod
        }
    }
}

/// Materiales compartidos por todos los chunks.
///
/// Un puñado de handles fijos (uno por color de debug) en lugar de un
/// `StandardMaterial` nuevo por chunk: miles de materiales idénticos rompen
/// el batching del renderer y multiplican los draw calls. Además NO desactivan
/// `cull_mode`, así el GPU descarta las caras traseras (≈mitad de fragmentos).
#[derive(Resource)]
pub struct ChunkMaterials {
    /// Terreno (chunks Real y LOD): uno solo para todos, así se agrupan.
    chunk: Handle<ChunkMaterial>,
    /// Agua: material translúcido compartido (turquesa, `AlphaMode::Blend`).
    water: Handle<StandardMaterial>,
}

impl FromWorld for ChunkMaterials {
    fn from_world(world: &mut World) -> Self {
        // Base blanca: el color real del suelo viene de los vertex colors; la
        // extensión de paleta aplica la variación de tono por voxel.
        let chunk = world
            .resource_mut::<Assets<ChunkMaterial>>()
            .add(ChunkMaterial {
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    ..default()
                },
                extension: PaletteExtension::default(),
            });


        // Material del agua: turquesa translúcido. El color/alpha viven aquí (los
        // vertex colors del agua son blancos). `cull_mode: None` para ver la
        // superficie desde bajo el agua.
        //
        // `AlphaToCoverage` en vez de `Blend`: `Blend` desactiva la escritura de
        // profundidad, así que el resultado depende del orden de dibujado, y ese
        // orden se ordena por entidad — con un hijo de agua por chunk (todos con
        // el origen del chunk como clave de orden) los chunks vecinos se
        // intercambian al moverse la cámara y la superficie parpadea.
        // `AlphaToCoverage` escribe profundidad (usa la cobertura MSAA para la
        // transparencia) → orden determinista, sin parpadeo.
        // ponytail: cuantiza el alpha a los samples de MSAA (se puede notar un
        // dithering fino). Si molesta más que el parpadeo, volver a
        // `AlphaMode::Blend` — es un cambio de una palabra.
        let water = {
            let c = crate::vegetation::config::WATER_COLOR;
            let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
            materials.add(StandardMaterial {
                base_color: Color::srgba(c[0], c[1], c[2], 0.65),
                alpha_mode: AlphaMode::AlphaToCoverage,
                cull_mode: None,
                perceptual_roughness: 0.2,
                ..default()
            })
        };

        Self { chunk, water }
    }
}

impl ChunkMaterials {
    pub fn chunk_handle(&self) -> Handle<ChunkMaterial> {
        self.chunk.clone()
    }

    /// Handle del material de agua translúcido (compartido por todos los chunks).
    pub fn water_handle(&self) -> Handle<StandardMaterial> {
        self.water.clone()
    }
}

/// Radio (en chunks, métrica de Chebyshev) alrededor de cada cuerpo dinámico en
/// el que los chunks tienen collider activo en Rapier.
const PHYSICS_CHUNK_RADIUS: i32 = 2;

/// Collider de un chunk, guardado fuera de Rapier. Solo los chunks cerca de un
/// cuerpo dinámico reciben un `Collider` real (ver `update_chunk_colliders_system`):
/// con miles de colliders, la broad phase de Rapier pagaba cada frame por pares
/// chunk-chunk que nunca colisionan.
#[derive(Component)]
pub struct ChunkCollider(pub Collider);

/// Marca la entidad HIJA que lleva la malla translúcida de agua de un chunk.
/// Permite volver a encontrarla para reconstruirla cuando el chunk se remalla
/// (ver `remesh_dirty_chunks_system`).
#[derive(Component)]
pub struct WaterMesh;

/// Recurso que rastrea qué chunks necesitan ser cargados
#[derive(Resource, Default)]
pub struct ChunkLoadQueue {
    // Chunks a cargar con su tipo (Real o Lod)
    pub to_load: VecDeque<(IVec3, ChunkType)>,
    pub to_unload: Vec<(IVec3, Entity)>,

    pub last_player_chunk: IVec3,
    pub total_loaded: usize,
    pub last_log_time: f32,
}

/// LODs indexados por COLUMNA (x,z de chunk). Viven aquí, NO en `ChunkMap`: un
/// LOD representa la columna entera (heightmap de alturas absolutas), así que no
/// compite por el slot `(x,0,z)` con un chunk Real. Se retiran cuando el terreno
/// Real cubre la columna, y se recrean antes de descargar el Real al alejarse
/// → transiciones sin huecos en ninguna dirección.
#[derive(Resource, Default)]
pub struct ColumnLods {
    pub columns: super::membership::MembershipMap<IVec2>,
}

/// Marcador para posiciones de chunk que son enteramente aire (por encima del
/// terreno). Ocupa lugar en `ChunkMap` para no re-evaluarlas, sin almacenar
/// voxels, mesh ni collider.
#[derive(Component)]
pub struct EmptyChunk;

/// Componente para chunks que están siendo generados asíncronamente
#[derive(Component)]
pub struct ChunkGenerationTask {
    /// La tarea async devuelve el chunk Y su collider ya construido (en el hilo de
    /// fondo): el mallado de colisión + el trimesh de Rapier salen del hilo
    /// principal. `None` si el chunk no tiene geometría colisionable.
    pub task: Task<(IVec3, BaseChunk, Option<Collider>)>,
    /// Posición del chunk, para ordenar la integración por cercanía al jugador
    /// SIN tener que pollear la tarea primero.
    pub chunk_pos: IVec3,
}

/// Mallado de render (opaco + agua opcional) corriendo en un hilo de fondo. El
/// chunk ya tiene `BaseChunk` y collider; le falta el `Mesh3d`.
#[derive(Component)]
pub struct ChunkMeshTask(Task<(Mesh, Option<Mesh>)>);

/// Destruye el mundo y reinicia los recursos de chunks.
///
/// Se ejecuta al volver al menú principal (desde InGame o Paused) para que una
/// nueva partida arranque limpia, sin chunks ni luces duplicadas.
pub fn teardown_world(
    mut commands: Commands,
    mut chunk_map: ResMut<ChunkMap>,
    mut load_queue: ResMut<ChunkLoadQueue>,
    mut column_lods: ResMut<ColumnLods>,
    chunks: Query<
        Entity,
        Or<(
            With<BaseChunk>,
            With<LodChunk>,
            With<ChunkGenerationTask>,
            With<EmptyChunk>,
        )>,
    >,
    lights: Query<Entity, With<DirectionalLight>>,
    mut voxel_diffs: ResMut<VoxelDiffs>,
) {
    // Despawnear chunks vía queries: solo devuelven entidades vivas, así
    // evitamos intentar destruir IDs obsoletos guardados en chunk_map.
    for entity in &chunks {
        commands.entity(entity).despawn();
    }
    for entity in &lights {
        commands.entity(entity).despawn();
    }

    chunk_map.chunks.clear();
    voxel_diffs.chunks.clear();
    column_lods.columns.clear(); // las entidades LOD ya se despawnearon vía `chunks`
    *load_queue = ChunkLoadQueue::default();
}

/// Sistema que detecta cuando el jugador se mueve y actualiza la cola de carga.
///
/// Las posiciones Real sin geometría se marcan `EmptyChunk` aquí mismo y no entran
/// en la cola: son ~2/3 del rango vertical y retrasaban a los que sí tienen geometría.
pub fn update_chunk_load_queue(
    mut commands: Commands,
    player_query: Query<&Transform, With<Player>>,
    mut chunk_map: ResMut<ChunkMap>,
    mut load_queue: ResMut<ChunkLoadQueue>,
    column_lods: Res<ColumnLods>,
    world_seed: Res<WorldSeed>,
    world_kind: Res<WorldKind>,
    voxel_diffs: Res<VoxelDiffs>,
) {
    let Ok(player_transform) = player_query.single() else {
        return;
    };

    // Convertir posición del jugador a coordenadas de chunk
    let player_chunk = world_pos_to_chunk_pos(player_transform.translation);

    // Solo actualizar si el jugador cambió de chunk
    if player_chunk == load_queue.last_player_chunk {
        return;
    }

    load_queue.last_player_chunk = player_chunk;

    let y_range = real_chunk_y_range(*world_kind);

    let radius_sq = CHUNK_LOAD_RADIUS * CHUNK_LOAD_RADIUS;
    let mut to_load_vec: Vec<(IVec3, ChunkType)> = Vec::new();
    let mut real_columns: Vec<IVec2> = Vec::new();

    // Cada columna del círculo se visita una vez: no hay duplicados que quitar.
    for cx in -CHUNK_LOAD_RADIUS..=CHUNK_LOAD_RADIUS {
        // Máximo Z para este X: z² <= r² - x²
        let max_z = ((radius_sq - cx * cx) as f32).sqrt() as i32;

        for cz in -max_z..=max_z {
            let column = IVec2::new(player_chunk.x + cx, player_chunk.z + cz);
            let slot = |y| IVec3::new(column.x, y, column.y);
            // Mapa finito: no generar nada fuera del límite del mundo
            if !is_inside_map(chunk_column_center(slot(0))) {
                continue;
            }

            let distance_chunks = ((cx * cx + cz * cz) as f32).sqrt() as i32;
            if ChunkType::from_distance(distance_chunks) == ChunkType::Lod {
                // Un LOD por COLUMNA, deduplicado contra `ColumnLods` y no contra
                // `chunk_map` (los LOD no viven ahí).
                if !column_lods.columns.contains_key(&column) {
                    to_load_vec.push((slot(0), ChunkType::Lod));
                }
                continue;
            }

            real_columns.push(column);
        }
    }

    // Con el nivel más alto en el mapa, los vacíos de la columna ya están marcados y
    // lo que falta es geometría. No vale mirar cualquier nivel: `setup` crea las
    // columnas del spawn solo hasta y=3.
    let is_classified = |column: &IVec2| {
        chunk_map.chunks.contains_key(&IVec3::new(column.x, *y_range.end(), column.y))
    };
    // En paralelo: con árboles anchos cada sondeo mira cientos de celdas, y en serie
    // el frame se atascaba al cruzar de chunk.
    let extents: HashMap<IVec2, ColumnExtent> = real_columns
        .iter()
        .copied()
        .filter(|column| !is_classified(column))
        .collect::<Vec<_>>()
        .into_par_iter()
        .map_init(
            || TerrainGenerator::new(world_seed.0, *world_kind),
            |terrain_gen, column| (column, ColumnExtent::probe(column, terrain_gen, world_seed.0)),
        )
        .collect();

    for column in real_columns {
        for chunk_pos in y_range.clone().map(|y| IVec3::new(column.x, y, column.y)) {
            if chunk_map.chunks.contains_key(&chunk_pos) {
                continue;
            }
            // Un chunk modificado por el jugador se genera siempre.
            let is_empty = extents.get(&column).is_some_and(|e| !e.has_geometry(chunk_pos.y))
                && !voxel_diffs.chunks.contains_key(&chunk_pos);
            if is_empty {
                chunk_map.chunks.insert(chunk_pos, commands.spawn(EmptyChunk).id());
            } else {
                to_load_vec.push((chunk_pos, ChunkType::Real));
            }
        }
    }

    // Ordenar por distancia al jugador (cargar los más cercanos primero)
    let player_pos = player_chunk;
    to_load_vec.sort_by_key(|(pos, _chunk_type)| {
        let dx = pos.x - player_pos.x;
        let dy = pos.y - player_pos.y;
        let dz = pos.z - player_pos.z;
        dx * dx + dy * dy + dz * dz
    });

    load_queue.to_load = VecDeque::from(to_load_vec);
    // La DESCARGA de chunks Real la hace `evict_real_to_lod_system` (asegura el
    // backdrop LOD antes de sacar el Real → sin huecos). Los LOD fuera de rango
    // los retira `retire_covered_lods_system`.
}

/// Sistema que inicia la generación asíncrona de chunks con caché
pub fn load_chunks_system(
    mut commands: Commands,
    mut chunk_map: ResMut<ChunkMap>,
    mut load_queue: ResMut<ChunkLoadQueue>,
    mut column_lods: ResMut<ColumnLods>,
    mut meshes: ResMut<Assets<Mesh>>,
    chunk_materials: Res<ChunkMaterials>,
    world_seed: Res<WorldSeed>,
    world_kind: Res<WorldKind>,
    voxel_diffs: Res<VoxelDiffs>,
    tasks_in_flight: Query<(), Or<(With<ChunkGenerationTask>, With<ChunkMeshTask>)>>,
) {
    let thread_pool = AsyncComputeTaskPool::get();
    let seed = world_seed.0;
    let kind = *world_kind;

    let mut in_flight = tasks_in_flight.iter().count();
    let start = std::time::Instant::now();

    while let Some(&(chunk_pos, chunk_type)) = load_queue.to_load.front() {
        let is_over_limit = match chunk_type {
            ChunkType::Real => in_flight >= MAX_CHUNKS_IN_FLIGHT,
            ChunkType::Lod => start.elapsed() >= std::time::Duration::from_millis(LOD_BUILD_BUDGET_MS),
        };
        if is_over_limit {
            break;
        }
        load_queue.to_load.pop_front();

        match chunk_type {
            ChunkType::Real => {
                // Verificar que no se haya cargado mientras tanto
                if chunk_map.chunks.contains_key(&chunk_pos) {
                    continue;
                }

                // Crear entidad placeholder y marcarla como "en generación"
                let chunk_entity = commands.spawn_empty().id();
                chunk_map.chunks.insert(chunk_pos, chunk_entity);

                // Copia los diffs de ESTE chunk antes de lanzar la tarea
                let chunk_diffs = voxel_diffs.chunks.get(&chunk_pos).cloned();

                let task = thread_pool.spawn(async move {
                    // El mallado de RENDER (con vecinos) se lanza desde
                    // complete_chunk_generation_system. Aquí, en el hilo de fondo,
                    // construimos el COLLIDER con un mesh simple solo-colisionable
                    // (sin vecinos) → saca el trabajo caro del hilo principal.
                    let _span = info_span!("chunk_generate").entered();
                    let mut base_chunk = BaseChunk::new(chunk_pos, seed, kind);

                    if let Some(diffs) = &chunk_diffs {
                        base_chunk.apply_diffs(diffs);
                    }
                    let collider = build_chunk_collider(&base_chunk);
                    (chunk_pos, base_chunk, collider)
                });

                commands
                    .entity(chunk_entity)
                    .insert(ChunkGenerationTask { task, chunk_pos });
                in_flight += 1;
            }

            ChunkType::Lod => {
                // Un LOD por columna: heightmap de superficie (síncrono, barato).
                // Vive en `ColumnLods`, NO en `chunk_map`.
                let column = IVec2::new(chunk_pos.x, chunk_pos.z);
                if column_lods.columns.contains_key(&column) {
                    continue;
                }

                let delta = chunk_pos - load_queue.last_player_chunk;
                let distance_chunks = ((delta.x.pow(2) + delta.z.pow(2)) as f32).sqrt() as i32;

                if let Some(entity) = spawn_column_lod(
                    &mut commands,
                    &mut meshes,
                    &chunk_materials,
                    chunk_pos,
                    distance_chunks,
                    seed,
                    kind,
                ) {
                    column_lods.columns.insert(column, entity);
                    load_queue.total_loaded += 1;
                }
            }
        }
    }
}

/// Construye y spawnea el LOD de una columna (heightmap de superficie, sin
/// colisión), BAJADO `LOD_DROP` metros para que un chunk Real encima gane el
/// z-test. Devuelve la entidad, o `None` si el mesh sale vacío. Compartido por la
/// carga normal y por la evicción Real→LOD (ambas necesitan crear el mismo LOD).
fn spawn_column_lod(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    chunk_materials: &ChunkMaterials,
    chunk_pos: IVec3,
    distance_chunks: i32,
    seed: i32,
    kind: WorldKind,
) -> Option<Entity> {
    #[cfg(feature = "tracy")]
    let _span = info_span!("column_lod_build").entered();
    let lod_level = LodLevel::from_distance(distance_chunks);
    let mut lod_chunk = LodChunk::new(chunk_pos, lod_level);
    let mut terrain_gen = TerrainGenerator::new(seed, kind);
    lod_chunk.generate_surface(&mut terrain_gen);

    let mesh = mesh_lod_chunk(&lod_chunk, seed, kind);
    if mesh.count_vertices() == 0 {
        return None;
    }

    Some(
        commands
            .spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(chunk_materials.chunk_handle()),
                Transform::from_xyz(0.0, -LOD_DROP, 0.0),
                lod_chunk,
                // Las teselas LOD quedan fuera del alcance de sombras (80 m), pero
                // las cascadas igual las dibujaban como proyectoras
                bevy::light::NotShadowCaster,
            ))
            .id(),
    )
}

/// Sistema que completa la generación de chunks cuando las tareas terminan
pub fn complete_chunk_generation_system(
    mut commands: Commands,
    mut load_queue: ResMut<ChunkLoadQueue>,
    mut task_query: Query<(Entity, &mut ChunkGenerationTask)>,
    chunk_map: Res<ChunkMap>,
    base_chunks: Query<&BaseChunk>,
    player_query: Query<&Transform, With<Player>>,
    time: Res<Time>,
) {
    // Posición del jugador en chunks: para integrar primero los huecos cercanos.
    let player_chunk = player_query
        .single()
        .map(|t| world_pos_to_chunk_pos(t.translation))
        .unwrap_or(IVec3::ZERO);

    // Ordenar las tareas por cercanía HORIZONTAL al jugador. El orden de
    // iter() del ECS es arbitrario; sin esto, dentro del presupuesto de tiempo
    // se podían integrar chunks lejanos antes que los huecos junto al jugador.
    let mut pending: Vec<(Entity, IVec3)> =
        task_query.iter().map(|(e, t)| (e, t.chunk_pos)).collect();
    pending.sort_by_key(|(_, pos)| {
        let dx = pos.x - player_chunk.x;
        let dz = pos.z - player_chunk.z;
        dx * dx + dz * dz
    });

    let mut completed_this_frame = 0;
    let start = std::time::Instant::now();

    for (entity, _) in pending {
        if start.elapsed() >= std::time::Duration::from_millis(CHUNK_COMPLETION_BUDGET_MS) {
            break;
        }

        let Ok((_, mut task)) = task_query.get_mut(entity) else {
            continue;
        };

        if let Some((_chunk_pos, base_chunk, collider)) =
            future::block_on(future::poll_once(&mut task.task))
        {
            // El mallado de RENDER necesita los vecinos, que solo se conocen ahora.
            // Se copia su capa de contacto (barato) y el mallado en sí va a otra
            // tarea de fondo; `complete_chunk_mesh_system` lo recoge.
            let borders = NeighborBorders::gather(base_chunk.position, &chunk_map, &base_chunks);
            let chunk_copy = base_chunk.clone();
            let mesh_task = AsyncComputeTaskPool::get().spawn(async move {
                let _span = info_span!("chunk_mesh").entered();
                let mesh = greedy_mesh_with_borders(&chunk_copy, &borders, MeshLayer::Opaque);
                // El pase del agua solo se paga si el chunk TIENE agua: en un bioma
                // seco devolvería una malla vacía tras todo el trabajo.
                let water = chunk_copy
                    .has_water()
                    .then(|| greedy_mesh_with_borders(&chunk_copy, &borders, MeshLayer::Water))
                    .filter(|m| m.count_vertices() > 0);
                (mesh, water)
            });

            // El BaseChunk entra YA (no al terminar el mesh) para que los chunks
            // que se integren después lo vean como vecino.
            let mut ec = commands.entity(entity);
            ec.insert((
                Transform::default(),
                base_chunk,
                ChunkMeshTask(mesh_task),
            ));
            // Collider sin RigidBody = estático para Rapier; con `RigidBody::Fixed`
            // Rapier hacía writeback de miles de cuerpos inmóviles cada frame.
            if let Some(collider) = collider {
                ec.insert(ChunkCollider(collider));
            }
            ec.remove::<ChunkGenerationTask>();

            load_queue.total_loaded += 1;
            completed_this_frame += 1;
        }
    }

    // Log progreso cada 2 segundos
    if time.elapsed_secs() - load_queue.last_log_time > 2.0 {
        load_queue.last_log_time = time.elapsed_secs();
        let pending = task_query.iter().count() - completed_this_frame;
        let in_queue = load_queue.to_load.len();
        info!(
            "Chunks: {} loaded, {} generating, {} in queue",
            load_queue.total_loaded, pending, in_queue
        );
    }
}

/// Inserta el mesh de render (y el agua) de los chunks cuya tarea de mallado
/// terminó. En el hilo principal solo queda registrar los assets.
pub fn complete_chunk_mesh_system(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    chunk_materials: Res<ChunkMaterials>,
    mut task_query: Query<(Entity, &mut ChunkMeshTask)>,
) {
    for (entity, mut task) in &mut task_query {
        let Some((mesh, water)) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };

        let mut ec = commands.entity(entity);
        ec.insert((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(chunk_materials.chunk_handle()),
        ));
        // El agua es una entidad hija (mismo espacio-mundo): se despawnea en
        // cascada con el chunk al descargarse. Sin collider: se atraviesa.
        if let Some(water) = water {
            ec.with_child((
                WaterMesh,
                Mesh3d(meshes.add(water)),
                MeshMaterial3d(chunk_materials.water_handle()),
                Transform::default(),
            ));
        }
        ec.remove::<ChunkMeshTask>();
    }
}

/// Sistema que descarga chunks lejanos
pub fn unload_chunks_system(
    mut commands: Commands,
    mut chunk_map: ResMut<ChunkMap>,
    mut load_queue: ResMut<ChunkLoadQueue>,
) {
    // Descargar hasta MAX_CHUNKS_TO_UNLOAD_PER_FRAME chunks por frame
    let chunks_to_unload = load_queue
        .to_unload
        .len()
        .min(MAX_CHUNKS_TO_UNLOAD_PER_FRAME);

    for _ in 0..chunks_to_unload {
        if let Some((chunk_pos, entity)) = load_queue.to_unload.pop() {
            // Limpiar el mapa SOLO si sigue apuntando a ESTA entidad. Al alejarse,
            // `evict_real_to_lod_system` ya la sacó del mapa antes de encolarla; si
            // el jugador volvió antes de que llegáramos aquí, `load_chunks_system`
            // recreó la posición con OTRA entidad. Borrar el slot a ciegas le robaría
            // el lugar → entidades huérfanas + regeneración en bucle. Solo hay que
            // despawnear la entidad vieja.
            if chunk_map.chunks.get(&chunk_pos) == Some(&entity) {
                chunk_map.chunks.remove(&chunk_pos);
            }
            commands.entity(entity).despawn();
        }
    }
}

/// Activa en Rapier los colliders de los chunks cercanos a cualquier cuerpo
/// dinámico (jugadores, drops; en multijugador también los remotos) y desactiva
/// el resto. Un `ChunkCollider` cambiado (voxel roto) se vuelve a insertar.
pub fn update_chunk_colliders_system(
    mut commands: Commands,
    chunk_map: Res<ChunkMap>,
    bodies: Query<(&RigidBody, &GlobalTransform)>,
    chunk_colliders: Query<(Ref<ChunkCollider>, Has<Collider>)>,
    active: Query<(Entity, &BaseChunk), (With<ChunkCollider>, With<Collider>)>,
) {
    let mut wanted = HashSet::new();
    for (body, transform) in &bodies {
        if *body != RigidBody::Dynamic {
            continue;
        }
        let center = world_pos_to_chunk_pos(transform.translation());
        let r = PHYSICS_CHUNK_RADIUS;
        for x in -r..=r {
            for y in -r..=r {
                for z in -r..=r {
                    wanted.insert(center + IVec3::new(x, y, z));
                }
            }
        }
    }

    for pos in &wanted {
        let Some(&entity) = chunk_map.chunks.get(pos) else { continue };
        let Ok((chunk_collider, has_collider)) = chunk_colliders.get(entity) else { continue };
        if !has_collider || chunk_collider.is_changed() {
            commands.entity(entity).insert(chunk_collider.0.clone());
        }
    }

    // HACK(DereckAn): una sola baja por frame. parry 0.25 (bevy_rapier 0.32) entra
    // en pánico con varias bajas sin un refit entre medias si el árbol se reduce a
    // una raíz parcial; arreglado en parry 0.28, que exige Bevy 0.18 (dimforge/parry#409).
    if let Some((entity, _)) = active.iter().find(|(_, chunk)| !wanted.contains(&chunk.position)) {
        commands.entity(entity).remove::<Collider>();
    }
}

/// Construye el collider de un chunk a partir de un mesh simple SOLO-COLISIONABLE
/// (sin vecinos, ignora el follaje). Pensado para correr en el hilo de fondo.
/// `None` si el chunk no tiene geometría colisionable.
pub fn build_chunk_collider(chunk: &BaseChunk) -> Option<Collider> {
    #[cfg(feature = "tracy")]
    let _span = info_span!("chunk_collider_build").entered();
    let mesh = crate::voxel::greedy_mesh_basechunk_collider_simple(chunk);
    (mesh.count_vertices() > 0).then(|| create_terrain_collider(&mesh))
}

/// Profundidad de terreno excavable que se conserva bajo la superficie, en
/// metros. Los chunks enteramente más profundos que esto se saltan (no se
/// mallan). Subir = más profundidad para excavar pero más chunks generados.
const DIGGABLE_DEPTH_M: f32 = 9.6; // ~3 chunks (BASE_CHUNK_SIZE * VOXEL_SIZE = 3.2 m)

/// Alturas del terreno y los árboles sobre la huella de una columna de chunks.
/// Se sondea una vez por columna y decide qué niveles Y tienen algo que mallar.
struct ColumnExtent {
    min_height: f32,
    max_height: f32,
    /// Voxel más alto de los árboles que tocan la columna.
    tree_ceiling: Option<i32>,
    kind: WorldKind,
}

impl ColumnExtent {
    /// Muestrea una rejilla 5×5: la frecuencia del ruido hace innecesario muestrear
    /// más fino sobre 3.2 m.
    fn probe(column: IVec2, terrain_gen: &mut TerrainGenerator, seed: i32) -> Self {
        let step = BASE_CHUNK_SIZE / 4; // 0, 8, 16, 24, 32
        let origin = column * BASE_CHUNK_SIZE as i32;
        let (mut min_height, mut max_height) = (f32::MAX, f32::MIN);
        for sx in (0..=BASE_CHUNK_SIZE).step_by(step) {
            for sz in (0..=BASE_CHUNK_SIZE).step_by(step) {
                let world_x = (origin.x + sx as i32) as f32 * VOXEL_SIZE;
                let world_z = (origin.y + sz as i32) as f32 * VOXEL_SIZE;
                let height = terrain_gen.biome_gen.generate_height(world_x, world_z);
                min_height = min_height.min(height);
                max_height = max_height.max(height);
            }
        }
        let tree_ceiling = crate::vegetation::trees::tree_ceiling_for_chunk(
            IVec3::new(column.x, 0, column.y),
            &mut terrain_gen.biome_gen,
            seed,
        );
        Self { min_height, max_height, tree_ceiling, kind: terrain_gen.biome_gen.kind() }
    }

    /// `false` si el chunk en `chunk_y` es puro aire o piedra a más de
    /// [`DIGGABLE_DEPTH_M`] bajo la superficie.
    fn has_geometry(&self, chunk_y: i32) -> bool {
        let bottom_m = chunk_y as f32 * BASE_CHUNK_SIZE as f32 * VOXEL_SIZE;
        let top_m = (chunk_y + 1) as f32 * BASE_CHUNK_SIZE as f32 * VOXEL_SIZE;

        // ~5 voxels de margen contra picos entre muestras, más lo que asoman el
        // pasto alto y las flores.
        let margin = 0.5 + crate::vegetation::grass::MAX_GROUND_PLANT_M;
        let has_terrain = self.max_height + margin >= bottom_m;
        // Manglar: sobre el terreno pero bajo el nivel del mar hay agua.
        let has_water = self.kind == WorldKind::Mangrove && bottom_m < SEA_LEVEL_M;
        let has_tree = self.tree_ceiling.is_some_and(|top| top >= chunk_y * BASE_CHUNK_SIZE as i32);
        let is_too_deep = top_m < self.min_height - DIGGABLE_DEPTH_M;

        (has_terrain || has_water || has_tree) && !is_too_deep
    }
}

/// Convierte posición mundial a posición de chunk
fn world_pos_to_chunk_pos(world_pos: Vec3) -> IVec3 {
    let chunk_size_meters = BASE_CHUNK_SIZE as f32 * 0.1; // VOXEL_SIZE = 0.1

    IVec3::new(
        (world_pos.x / chunk_size_meters).floor() as i32,
        (world_pos.y / chunk_size_meters).floor() as i32, // calcula Y
        (world_pos.z / chunk_size_meters).floor() as i32,
    )
}

/// Chunks Y que se cargan por columna Real. Toda posición del rango acaba como
/// `BaseChunk` mallado o `EmptyChunk`; el terreno lejano usa eso para saber
/// cuándo una columna está completa.
pub fn real_chunk_y_range(kind: WorldKind) -> std::ops::RangeInclusive<i32> {
    // Techo = suelo más alto + árbol más alto, en chunks de 3.2 m. Medido:
    // normal ~10.6 m de suelo + pinos de hasta ~17.7 m (≈28.3 m → y=8);
    // desierto ~18 m de dunas + cactus de ~7 m (≈25 m → y=7). Uno de margen.
    let y_max = match kind {
        WorldKind::Desert => 8,
        WorldKind::Normal => 9,
        // Montañas heladas: ~55.9 m de suelo + pinos de ~17.7 m (≈73.6 m → y=22).
        WorldKind::Ice | WorldKind::Test | WorldKind::Benchmark => 23,
        // Manglar: los islotes son bajos (~2.5 m) pero los robles realistas de la
        // tierra seca llegan a ~10 m, así que su copa cae en el chunk y=4. Con
        // techo 3 saldrían decapitados en plano a y=127 voxels.
        WorldKind::Mangrove => 4,
    };
    -1..=y_max
}

/// Mitad "LOD → Real" de la transición, sin huecos: RETIRA el backdrop LOD de una
/// columna solo cuando el terreno Real ya la cubre (su chunk de superficie existe
/// y está mallado). Hasta entonces el LOD sigue visible mientras el Real se genera
/// async, así nunca aparece un hueco. También descarga los LOD fuera de rango.
///
/// Corre cada frame (la cobertura Real puede completarse con el jugador quieto).
pub fn retire_covered_lods_system(
    mut commands: Commands,
    mut column_lods: ResMut<ColumnLods>,
    chunk_map: Res<ChunkMap>,
    meshed_chunks: Query<(), (With<BaseChunk>, Without<ChunkMeshTask>)>,
    player_query: Query<&Transform, With<Player>>,
    world_seed: Res<WorldSeed>,
    world_kind: Res<WorldKind>,
) {
    let Ok(player_transform) = player_query.single() else {
        return;
    };
    let player_chunk = world_pos_to_chunk_pos(player_transform.translation);
    let mut terrain_gen = TerrainGenerator::new(world_seed.0, *world_kind);

    let chunk_m = BASE_CHUNK_SIZE as f32 * VOXEL_SIZE;
    let half = BASE_CHUNK_SIZE as i32 / 2;
    let unload_sq = CHUNK_UNLOAD_RADIUS * CHUNK_UNLOAD_RADIUS;
    let real_sq = REAL_RADIUS * REAL_RADIUS;

    let mut retired: Vec<IVec2> = Vec::new();
    for (&column, &lod_entity) in &column_lods.columns {
        let dx = column.x - player_chunk.x;
        let dz = column.y - player_chunk.z;
        let dist_sq = dx * dx + dz * dz;

        // Fuera de rango → descargar el LOD.
        if dist_sq > unload_sq {
            commands.entity(lod_entity).despawn();
            retired.push(column);
            continue;
        }

        // Solo columnas cercanas pueden estar cubiertas por chunks Real.
        if dist_sq > real_sq {
            continue;
        }

        // Chunk Real de la SUPERFICIE de la columna (centro de su huella).
        let world_x = (column.x * BASE_CHUNK_SIZE as i32 + half) as f32 * VOXEL_SIZE;
        let world_z = (column.y * BASE_CHUNK_SIZE as i32 + half) as f32 * VOXEL_SIZE;
        let surface_m = terrain_gen.biome_gen.generate_height(world_x, world_z);
        let surface_y = (surface_m / chunk_m).floor() as i32;
        let surface_pos = IVec3::new(column.x, surface_y, column.y);

        let covered = chunk_map
            .chunks
            .get(&surface_pos)
            .is_some_and(|&e| meshed_chunks.contains(e));
        if covered {
            commands.entity(lod_entity).despawn();
            retired.push(column);
        }
    }
    for column in retired {
        column_lods.columns.remove(&column);
    }
}

/// Mitad "Real → LOD" de la transición, sin huecos: cuando una columna sale del
/// rango Real, primero ASEGURA su backdrop LOD (lo crea si falta) y solo después
/// saca del mapa sus chunks Real y los encola para despawnear (con presupuesto en
/// `unload_chunks_system`). Como el LOD ya cubre la columna, no hay hueco.
///
/// Solo actúa al cambiar de chunk (los Real solo salen de rango al moverse).
pub fn evict_real_to_lod_system(
    mut commands: Commands,
    mut column_lods: ResMut<ColumnLods>,
    mut chunk_map: ResMut<ChunkMap>,
    mut load_queue: ResMut<ChunkLoadQueue>,
    mut meshes: ResMut<Assets<Mesh>>,
    chunk_materials: Res<ChunkMaterials>,
    player_query: Query<&Transform, With<Player>>,
    world_seed: Res<WorldSeed>,
    world_kind: Res<WorldKind>,
    empty_chunks: Query<(), With<EmptyChunk>>,
    mut last_chunk: Local<IVec3>,
) {
    let Ok(player_transform) = player_query.single() else {
        return;
    };
    let player_chunk = world_pos_to_chunk_pos(player_transform.translation);
    if player_chunk == *last_chunk {
        return;
    }
    *last_chunk = player_chunk;

    let seed = world_seed.0;
    let kind = *world_kind;
    let keep_sq = REAL_KEEP * REAL_KEEP;

    // Chunks (Real / vacíos / generándose) cuya columna salió del rango Real.
    let mut to_remove: Vec<(IVec3, Entity)> = Vec::new();
    let mut columns_beyond: HashSet<IVec2> = HashSet::new();
    for (&pos, &entity) in &chunk_map.chunks {
        let dx = pos.x - player_chunk.x;
        let dz = pos.z - player_chunk.z;
        if dx * dx + dz * dz > keep_sq {
            to_remove.push((pos, entity));
            columns_beyond.insert(IVec2::new(pos.x, pos.z));
        }
    }
    if to_remove.is_empty() {
        return;
    }

    // 1) Asegurar el LOD de cada columna ANTES de descargar su Real.
    for &column in &columns_beyond {
        if column_lods.columns.contains_key(&column) {
            continue;
        }
        let dx = column.x - player_chunk.x;
        let dz = column.y - player_chunk.z;
        let distance_chunks = ((dx * dx + dz * dz) as f32).sqrt() as i32;
        if distance_chunks > CHUNK_LOAD_RADIUS {
            continue; // fuera del rango LOD: no hace falta backdrop
        }
        let chunk_pos = IVec3::new(column.x, 0, column.y);
        if let Some(entity) = spawn_column_lod(
            &mut commands,
            &mut meshes,
            &chunk_materials,
            chunk_pos,
            distance_chunks,
            seed,
            kind,
        ) {
            column_lods.columns.insert(column, entity);
        }
    }

    // 2) Sacar del mapa YA (para no re-encolar) y despawnear con presupuesto. Los
    // vacíos se despawnean ya: no tienen malla y agotaban el presupuesto.
    for (pos, entity) in to_remove {
        chunk_map.chunks.remove(&pos);
        if empty_chunks.contains(entity) {
            commands.entity(entity).despawn();
        } else {
            load_queue.to_unload.push((pos, entity));
        }
    }
}

/// Centro XZ (metros) de la columna de chunks que contiene `chunk_pos`.
fn chunk_column_center(chunk_pos: IVec3) -> Vec2 {
    (Vec2::new(chunk_pos.x as f32, chunk_pos.z as f32) + 0.5) * BASE_CHUNK_SIZE as f32 * VOXEL_SIZE
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn chunk_columns_stop_at_the_x_edge_of_the_map() {
        // Columna 468: centro en 1499.2 m (dentro); 469: 1502.4 m (fuera).
        let inside = |x| is_inside_map(chunk_column_center(IVec3::new(x, 0, 0)));
        assert_eq!((inside(468), inside(469), inside(-469), inside(-470)), (true, false, true, false));
    }

    /// Mundo de benchmark con el jugador en `player_chunk` y la cola ya calculada.
    fn world_with_updated_queue(player_chunk: IVec3) -> World {
        let mut world = World::new();
        world.insert_resource(ChunkMap { chunks: default() });
        world.insert_resource(ChunkLoadQueue { last_player_chunk: IVec3::MAX, ..default() });
        world.init_resource::<ColumnLods>();
        world.init_resource::<VoxelDiffs>();
        world.insert_resource(WorldSeed::TEST);
        world.insert_resource(WorldKind::Benchmark);
        world.spawn((Player::default(), Transform::from_translation(player_chunk.as_vec3() * 3.2 + 1.6)));
        world.run_system_once(update_chunk_load_queue).unwrap();
        world
    }

    fn is_queued(world: &World, pos: IVec3) -> bool {
        world.resource::<ChunkLoadQueue>().to_load.contains(&(pos, ChunkType::Real))
    }

    #[test]
    fn a_sky_slot_is_marked_empty_without_entering_the_queue() {
        let world = world_with_updated_queue(IVec3::new(0, 1, 0));
        let sky = IVec3::new(0, 20, 0);

        let entity = world.resource::<ChunkMap>().chunks.get(&sky).copied();

        assert!(entity.is_some_and(|e| world.entity(e).contains::<EmptyChunk>()) && !is_queued(&world, sky));
    }

    /// Suelo a 2.4 m: el pasto alto llega a 3.4 m y asoma en el chunk y=1 (3.2 m).
    #[test]
    fn a_slot_reached_only_by_tall_grass_has_geometry() {
        let extent = ColumnExtent {
            min_height: 2.4,
            max_height: 2.4,
            tree_ceiling: None,
            kind: WorldKind::Normal,
        };
        assert!(extent.has_geometry(1));
    }

    #[test]
    fn a_surface_slot_enters_the_queue() {
        // El carril está a 4 m: chunk y=1.
        let world = world_with_updated_queue(IVec3::new(0, 1, 0));

        assert!(is_queued(&world, IVec3::new(0, 1, 0)));
    }

    #[test]
    fn a_sky_slot_edited_by_the_player_enters_the_queue() {
        let mut world = world_with_updated_queue(IVec3::new(0, 1, 0));
        let edited = IVec3::new(0, 20, 0);
        world.resource_mut::<ChunkMap>().chunks.clear();
        world.resource_mut::<VoxelDiffs>().chunks.insert(edited, default());
        world.resource_mut::<ChunkLoadQueue>().last_player_chunk = IVec3::MAX;

        world.run_system_once(update_chunk_load_queue).unwrap();

        assert!(is_queued(&world, edited));
    }

    #[test]
    fn a_sky_slot_above_a_column_created_at_spawn_does_not_enter_the_queue() {
        let mut world = world_with_updated_queue(IVec3::new(0, 1, 0));
        let spawn_chunk = world.spawn_empty().id();
        let mut chunk_map = world.resource_mut::<ChunkMap>();
        chunk_map.chunks.clear();
        chunk_map.chunks.insert(IVec3::new(0, 1, 0), spawn_chunk);
        world.resource_mut::<ChunkLoadQueue>().last_player_chunk = IVec3::MAX;

        world.run_system_once(update_chunk_load_queue).unwrap();

        assert!(!is_queued(&world, IVec3::new(0, 20, 0)));
    }

    #[test]
    fn a_surface_slot_still_waiting_stays_queued_after_the_player_moves() {
        let mut world = world_with_updated_queue(IVec3::new(0, 1, 0));
        let mut players = world.query_filtered::<&mut Transform, With<Player>>();
        players.single_mut(&mut world).unwrap().translation.z += 3.2;

        world.run_system_once(update_chunk_load_queue).unwrap();

        assert!(is_queued(&world, IVec3::new(0, 1, 0)));
    }

    #[test]
    fn loading_stops_at_the_limit_of_chunks_in_flight() {
        AsyncComputeTaskPool::get_or_init(default);
        let mut world = world_with_updated_queue(IVec3::new(0, 1, 0));
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<ChunkMaterial>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<ChunkMaterials>();

        world.run_system_once(load_chunks_system).unwrap();
        world.run_system_once(load_chunks_system).unwrap();

        let in_flight = world.query::<&ChunkGenerationTask>().iter(&world).count();
        assert_eq!(in_flight, MAX_CHUNKS_IN_FLIGHT);
    }

    /// Mundo con un cuerpo dinámico en el origen y dos chunks con collider
    /// guardado: uno junto al cuerpo y otro lejos. Devuelve (cerca, lejos).
    fn world_with_body_and_chunks() -> (World, Entity, Entity) {
        let mut world = World::new();
        let mut chunk_map = ChunkMap { chunks: default() };
        let mut spawn_chunk = |world: &mut World, pos: IVec3| {
            let entity = world
                .spawn((BaseChunk::new(pos, 0, WorldKind::Normal), ChunkCollider(Collider::ball(1.0))))
                .id();
            chunk_map.chunks.insert(pos, entity);
            entity
        };
        let near = spawn_chunk(&mut world, IVec3::new(1, 0, 0));
        let far = spawn_chunk(&mut world, IVec3::new(PHYSICS_CHUNK_RADIUS + 1, 0, 0));
        world.insert_resource(chunk_map);
        world.spawn((RigidBody::Dynamic, GlobalTransform::default()));
        (world, near, far)
    }

    #[test]
    fn chunk_near_a_dynamic_body_gets_a_rapier_collider() {
        let (mut world, near, _) = world_with_body_and_chunks();

        world.run_system_once(update_chunk_colliders_system).unwrap();

        assert!(world.entity(near).contains::<Collider>());
    }

    #[test]
    fn chunk_far_from_every_dynamic_body_loses_its_rapier_collider() {
        let (mut world, _, far) = world_with_body_and_chunks();
        world.entity_mut(far).insert(Collider::ball(1.0));

        world.run_system_once(update_chunk_colliders_system).unwrap();

        assert!(!world.entity(far).contains::<Collider>());
    }

    #[test]
    fn at_most_one_rapier_collider_is_removed_per_frame() {
        let (mut world, _, far) = world_with_body_and_chunks();
        let farther = IVec3::new(PHYSICS_CHUNK_RADIUS + 2, 0, 0);
        let farther = world
            .spawn((BaseChunk::new(farther, 0, WorldKind::Normal), ChunkCollider(Collider::ball(1.0))))
            .id();
        world.entity_mut(far).insert(Collider::ball(1.0));
        world.entity_mut(farther).insert(Collider::ball(1.0));

        world.run_system_once(update_chunk_colliders_system).unwrap();

        let still_active = [far, farther].map(|e| world.entity(e).contains::<Collider>());
        assert_eq!(still_active.iter().filter(|&&has| has).count(), 1);
    }
}
