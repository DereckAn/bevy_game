//! Sistema de destruccion de voxels
//!
//! Premite al jugador romper voxels usando herramientas.

use super::{
    chunk_loading::{build_chunk_collider, ChunkCollider, ChunkMeshTask},
    greedy_meshing::{greedy_mesh_basechunk, greedy_mesh_basechunk_water},
    tools::{Tool, ToolType},
    BaseChunk, VoxelType, VOXEL_TYPE_COUNT,
};
use crate::core::constants::{BASE_CHUNK_SIZE, VOXEL_SIZE};
use crate::{
    physics::{spawn_rapier_voxel_drop, Collider, DropAssets},
    player::components::Player,
};
use bevy::prelude::*;
use std::collections::HashMap;

// ============================================================================
// COMPONENTS
// ============================================================================

/// Component que rastrea el progreso de destruccion de un voxel.
#[derive(Component, Debug)]
pub struct VoxelBreaking {
    // Posicion del chunk que contiene el voxel.
    pub chunk_pos: IVec3,

    // Posicion local del voxel dnetro del chunk (0-31).]
    pub local_pos: IVec3,

    // Preogreso de destruccion (0.0 = intacto - 1.0 = roto).
    pub progress: f32,

    // Tiempo total necesario para romper este voxel.
    pub break_time: f32,
}

#[derive(Resource)]
pub struct ChunkMap {
    pub chunks: super::membership::MembershipMap<IVec3>,
}

/// Marca un chunk cuyo mesh/collider quedó obsoleto tras romper voxels.
/// `remesh_dirty_chunks_system` lo regenera con presupuesto de tiempo.
#[derive(Component)]
pub struct DirtyChunk;

/// Keep the live mesh until its replacement has been prepared by the renderer.
/// A newer dig replaces this component, making any older acknowledgement stale.
#[derive(Component)]
pub(crate) struct PendingChunkMesh {
    pub mesh: Handle<Mesh>,
    pub water: Option<Handle<Mesh>>,
}

/// Vocels modificados por el jugador, agrupados por chunk
///
/// el mundo autoritativo es "seed + estos diffs" : al regenerar un chunk
/// (carga normal o venversionLOD -> real) se aplican encima del terreno
/// procedural, asi las modificaciones del jugador sovreviven.
#[derive(Resource, Debug, Default)]
pub struct VoxelDiffs {
    /// chunk_pos -> (local_pos -> voxel_type)
    pub chunks: HashMap<IVec3, HashMap<IVec3, VoxelType>>,
}

// ============================================================================
// HELPER FUNCTIONS
// ============================================================================

/// Calcula el timepo necesario para romper un voxel.
///
/// # Parametros
/// voxel_type: Tipo de voxel a romper
/// tool_type: Heramienta siendo usada
///
/// # Retorna
/// Tiempo en segundos para romper el voxel.
pub fn calculate_break_time(voxel_type: VoxelType, tool_type: ToolType) -> f32 {
    // Ontener dureza del voxel
    let hardness = voxel_type.properties().hardness;

    // Obtener efectividad de la herramienta
    let effectiveness = tool_type.effectiveness_against(voxel_type);

    // Obtener multiplicador de velocidad de la herramienta
    let speed = tool_type.properties().speed_multiplier;

    // Formula: tiempo_base * hardness / (effectiveness * speed)
    // Tiempo base 1 segundo
    let base_time = 1.0;

    if effectiveness == 0.0 || speed == 0.0 {
        return 999.0; // Practicamente impoisble de romper
    }

    base_time * hardness / (effectiveness * speed)
}

/// Convierte una posicion mundial a la posicion de chunk y posicion local.
///
/// # Retorna
/// (chunk_pos, local_pos, voxel_pos_in_chunk)
pub fn world_to_voxel(world_pos: Vec3) -> (IVec3, IVec3, IVec3) {
    // Convertir a coordenadas de voxel
    let voxel_x = (world_pos.x / VOXEL_SIZE).floor() as i32;
    let voxel_y = (world_pos.y / VOXEL_SIZE).floor() as i32;
    let voxel_z = (world_pos.z / VOXEL_SIZE).floor() as i32;

    // Calcular la posicion del chunk
    let chunk_x = voxel_x.div_euclid(BASE_CHUNK_SIZE as i32);
    let chunk_y = voxel_y.div_euclid(BASE_CHUNK_SIZE as i32);
    let chunk_z = voxel_z.div_euclid(BASE_CHUNK_SIZE as i32);

    // Calcular la posicion local del voxel dentro del chunk
    let local_x = voxel_x.rem_euclid(BASE_CHUNK_SIZE as i32);
    let local_y = voxel_y.rem_euclid(BASE_CHUNK_SIZE as i32);
    let local_z = voxel_z.rem_euclid(BASE_CHUNK_SIZE as i32);

    (
        IVec3::new(chunk_x, chunk_y, chunk_z),
        IVec3::new(local_x, local_y, local_z),
        IVec3::new(voxel_x, voxel_y, voxel_z),
    )
}

/// Realiza un raycast usando algoritmo DDA para detectar el voxel mas cercano.
///
/// DDA (Digital Differential Analyzer) es mucho mas eficiente que point-by-point
/// porque camina exactamente por los voxels que toca el rayo.
///
/// # Parametros
/// - origin: Punto de inicio del rayo (posicion de la camara)
/// - direction: Direccion del rayo (direccion de la camara)  
/// - max_distance: Distancia maxima del raycast (en metros)
/// - chunk_map: Mapa de chunks disponibles
/// - chunks: Query de todos los chunks en el mundo
///
/// # Retorna
/// Some((chunk_entity, chunk_pos, local_pos, voxel_type)) si encuentra un voxel solido
/// None si no encuentra nada
pub fn raycast_voxel(
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    chunk_map: &ChunkMap,
    chunks: &Query<&BaseChunk>,
) -> Option<(Entity, IVec3, IVec3, VoxelType)> {
    let dir = direction.normalize();

    // Convertir origen a coordenadas de voxel
    let mut voxel_pos = IVec3::new(
        (origin.x / VOXEL_SIZE).floor() as i32,
        (origin.y / VOXEL_SIZE).floor() as i32,
        (origin.z / VOXEL_SIZE).floor() as i32,
    );

    // Calcular direccion del paso (1 o -1 para cada eje)
    let step = IVec3::new(
        if dir.x > 0.0 { 1 } else { -1 },
        if dir.y > 0.0 { 1 } else { -1 },
        if dir.z > 0.0 { 1 } else { -1 },
    );

    // Calcular distancia hasta el siguiente voxel en cada eje
    let mut t_max = Vec3::new(
        if dir.x != 0.0 {
            let next_boundary = if dir.x > 0.0 {
                (voxel_pos.x + 1) as f32 * VOXEL_SIZE
            } else {
                voxel_pos.x as f32 * VOXEL_SIZE
            };
            (next_boundary - origin.x) / dir.x
        } else {
            f32::INFINITY
        },
        if dir.y != 0.0 {
            let next_boundary = if dir.y > 0.0 {
                (voxel_pos.y + 1) as f32 * VOXEL_SIZE
            } else {
                voxel_pos.y as f32 * VOXEL_SIZE
            };
            (next_boundary - origin.y) / dir.y
        } else {
            f32::INFINITY
        },
        if dir.z != 0.0 {
            let next_boundary = if dir.z > 0.0 {
                (voxel_pos.z + 1) as f32 * VOXEL_SIZE
            } else {
                voxel_pos.z as f32 * VOXEL_SIZE
            };
            (next_boundary - origin.z) / dir.z
        } else {
            f32::INFINITY
        },
    );

    // Calcular incremento de distancia para cada eje
    let t_delta = Vec3::new(
        if dir.x != 0.0 {
            VOXEL_SIZE / dir.x.abs()
        } else {
            f32::INFINITY
        },
        if dir.y != 0.0 {
            VOXEL_SIZE / dir.y.abs()
        } else {
            f32::INFINITY
        },
        if dir.z != 0.0 {
            VOXEL_SIZE / dir.z.abs()
        } else {
            f32::INFINITY
        },
    );

    let max_steps = (max_distance / VOXEL_SIZE) as i32 + 1;

    // Algoritmo DDA principal
    for _ in 0..max_steps {
        // Convertir posicion de voxel a chunk y posicion local
        let (chunk_pos, local_pos, _) = world_to_voxel(Vec3::new(
            voxel_pos.x as f32 * VOXEL_SIZE + VOXEL_SIZE * 0.5,
            voxel_pos.y as f32 * VOXEL_SIZE + VOXEL_SIZE * 0.5,
            voxel_pos.z as f32 * VOXEL_SIZE + VOXEL_SIZE * 0.5,
        ));

        // Verificar si tenemos este chunk
        if let Some(&chunk_entity) = chunk_map.chunks.get(&chunk_pos) {
            if let Ok(chunk) = chunks.get(chunk_entity) {
                // Verificar limites del chunk
                if local_pos.x >= 0
                    && local_pos.x < BASE_CHUNK_SIZE as i32
                    && local_pos.y >= 0
                    && local_pos.y < BASE_CHUNK_SIZE as i32
                    && local_pos.z >= 0
                    && local_pos.z < BASE_CHUNK_SIZE as i32
                {
                    let voxel_type = chunk.voxel_types[local_pos.x as usize][local_pos.y as usize]
                        [local_pos.z as usize];

                    if voxel_type.is_solid() {
                        return Some((chunk_entity, chunk_pos, local_pos, voxel_type));
                    }
                }
            }
        }

        // Avanzar al siguiente voxel usando DDA
        if t_max.x < t_max.y && t_max.x < t_max.z {
            // Avanzar en X
            voxel_pos.x += step.x;
            t_max.x += t_delta.x;
        } else if t_max.y < t_max.z {
            // Avanzar en Y
            voxel_pos.y += step.y;
            t_max.y += t_delta.y;
        } else {
            // Avanzar en Z
            voxel_pos.z += step.z;
            t_max.z += t_delta.z;
        }

        // Verificar si hemos excedido la distancia maxima
        let current_distance = (Vec3::new(
            voxel_pos.x as f32 * VOXEL_SIZE,
            voxel_pos.y as f32 * VOXEL_SIZE,
            voxel_pos.z as f32 * VOXEL_SIZE,
        ) - origin)
            .length();

        if current_distance > max_distance {
            break;
        }
    }

    None
}

// ============================================================================
// BEVY SYSTEMS
// ============================================================================

/// Sistema que detecta cuando el jugador intenta romper un voxel.
///
/// Solo se ejecuta cuando el jugador presiona el boton de romper.
pub fn start_voxel_breaking_system(
    mouse_input: Res<ButtonInput<MouseButton>>,
    camera_query: Query<&GlobalTransform, With<Camera>>,
    chunk_map: Res<ChunkMap>,
    chunks: Query<&BaseChunk>,
    player_query: Query<&Tool, With<Player>>,
    mut commands: Commands,
    mut breaking_query: Query<(Entity, &mut VoxelBreaking)>,
) {
    // Solo ejecuta si preional el boton izquierdo
    if !mouse_input.pressed(MouseButton::Left) {
        // Si suelta el boton, cancelar destruccion en progreso
        for (entity, _) in breaking_query.iter() {
            commands.entity(entity).despawn();
        }
        return;
    }

    // Obtener la camara (posicion y direccion)
    let Ok(camera_transform) = camera_query.single() else {
        return; // No hay camara.
    };

    let ray_origin = camera_transform.translation();
    let ray_direction = camera_transform.forward().as_vec3();

    // Hacer raycast para encontrar voxel
    let Some((_chunk_entity, chunk_pos, local_pos, voxel_type)) = raycast_voxel(
        ray_origin,
        ray_direction,
        5.0, // Maximo 5 metros de distancia
        &chunk_map,
        &chunks,
    ) else {
        // No encontro nada, cnacelar destruccion
        for (entity, _) in breaking_query.iter() {
            commands.entity(entity).despawn();
        }
        return;
    };

    // Obtener herramienta del jugador
    let tool_type = player_query
        .single()
        .map(|tool| tool.tool_type)
        .unwrap_or(ToolType::None);

    // Calcular tiempo de destruccion
    let break_time = calculate_break_time(voxel_type, tool_type);

    // Verificar si ya estamos rompiendo este voxel
    let mut found_existing = false;
    for (entity, breaking) in breaking_query.iter_mut() {
        if breaking.chunk_pos == chunk_pos && breaking.local_pos == local_pos {
            // Ya estamos rompiendo este voxel, no hacer nada
            found_existing = true;
            break;
        } else {
            // Estamos mirandop otro voxel, cancelar el anterior
            commands.entity(entity).despawn();
        }
    }

    // Si no existe crear nuevo componente de destruccion
    if !found_existing {
        commands.spawn(VoxelBreaking {
            chunk_pos,
            local_pos,
            progress: 0.0,
            break_time,
        });
    }
}

/// Sistema que actualiza el progreso de destruccion de voxels.
///
/// Se ejecuta cada frame para actualizar el progreso.
pub fn update_voxel_breaking_system(
    time: Res<Time>,
    mut breaking_query: Query<(Entity, &mut VoxelBreaking)>,
    mut chunks: Query<&mut BaseChunk>,
    chunk_map: Res<ChunkMap>,
    mut commands: Commands,
    mut player_query: Query<(&mut Tool, &Transform), With<Player>>,
    mut voxel_diffs: ResMut<VoxelDiffs>,
    drop_assets: Res<DropAssets>,
) {
    for (entity, mut breaking) in breaking_query.iter_mut() {
        // Actualizar preogreso basado en tiempo
        breaking.progress += time.delta_secs() / breaking.break_time;

        // Si llego a 100%, romper el voxel
        if breaking.progress >= 1.0 {
            // Obtener el chunk
            if let Some(&chunk_entity) = chunk_map.chunks.get(&breaking.chunk_pos) {
                // Primero modificar el chunk
                let broken_voxel_type = if let Ok(mut chunk) = chunks.get_mut(chunk_entity) {
                    // Obtener herramienta para el patron de destruccion
                    let tool_type = player_query
                        .single()
                        .map(|(tool, _)| tool.tool_type)
                        .unwrap_or(ToolType::None);
                    let destruction_pattern = tool_type.get_destruction_pattern();

                    // Destruir multiples voxels segun el patron. Un voxel roto =
                    // un item: contamos por tipo y soltamos un único drop por
                    // tipo con la cantidad exacta (evita cientos de cuerpos
                    // físicos cuando el patrón es grande).
                    let mut drop_counts = [0u32; VOXEL_TYPE_COUNT];
                    for offset in destruction_pattern {
                        let target_x = (breaking.local_pos.x + offset.x) as usize;
                        let target_y = (breaking.local_pos.y + offset.y) as usize;
                        let target_z = (breaking.local_pos.z + offset.z) as usize;

                        // Verificar limites del chunk
                        if target_x < BASE_CHUNK_SIZE
                            && target_y < BASE_CHUNK_SIZE
                            && target_z < BASE_CHUNK_SIZE
                        {
                            let voxel_type = chunk.voxel_types[target_x][target_y][target_z];

                            // Solo destruir si es sólido
                            if voxel_type.is_solid() {
                                // Convertir a aire
                                chunk.voxel_types[target_x][target_y][target_z] = VoxelType::Air;

                                voxel_diffs
                                    .chunks
                                    .entry(breaking.chunk_pos)
                                    .or_default()
                                    .insert(
                                        IVec3::new(
                                            target_x as i32,
                                            target_y as i32,
                                            target_z as i32,
                                        ),
                                        VoxelType::Air,
                                    );

                                // Follaje/arbustos no sueltan nada.
                                if !matches!(voxel_type, VoxelType::Foliage | VoxelType::Bush) {
                                    drop_counts[voxel_type as usize] += 1;
                                }
                            }
                        }
                    }

                    // Un drop por tipo, en el centro del voxel golpeado (acaba de
                    // quedar vacío) y despedido hacia el jugador, que es por donde
                    // el cráter está abierto.
                    let voxel = breaking.chunk_pos * BASE_CHUNK_SIZE as i32 + breaking.local_pos;
                    let center = (voxel.as_vec3() + 0.5) * VOXEL_SIZE;
                    let eject_direction = player_query
                        .single()
                        .map(|(_, player)| (player.translation - center).normalize_or(Vec3::Y))
                        .unwrap_or(Vec3::Y);
                    let mut total_drops = 0;
                    for (id, &count) in drop_counts.iter().enumerate() {
                        if count == 0 {
                            continue;
                        }
                        total_drops += count;
                        spawn_rapier_voxel_drop(
                            &mut commands,
                            &drop_assets,
                            VoxelType::from_u8(id as u8),
                            count,
                            center,
                            eject_direction,
                            time.elapsed_secs(),
                        );
                    }
                    info!("Roto cráter: {} voxels", total_drops);
                    Some(VoxelType::Air) // Retorna algo para que compile
                } else {
                    None
                };

                // Marcar el chunk como sucio (tras liberar el borrow mutable).
                if let Some(_) = broken_voxel_type {
                    // `remesh_dirty_chunks_system` lo remalla con presupuesto de
                    // tiempo: coalesce varias roturas y saca el remallado +
                    // collider (caro) del sistema de input.
                    commands.entity(chunk_entity).insert(DirtyChunk);

                    // Danar herramienta del jugador
                    if let Ok((mut tool, _)) = player_query.single_mut() {
                        let broke = tool.damage(1); // 1 punto de durabilidad
                        if broke {
                            info!("Herramienta rota");
                            // TODO: Cambiar a manos (ToolType::None) Tambien hacer que desaparesca la heramienta
                        }
                    }

                    if let Some(voxel_type) = broken_voxel_type {
                        info!("voxel roto {:?} en {:?}", voxel_type, breaking.local_pos);
                    }
                }
            }

            // Eliminar el componente de destruccion
            commands.entity(entity).despawn();
        }
    }
}

/// Presupuesto de remallado por destrucción (ms/frame).
const DIRTY_REMESH_BUDGET_MS: u64 = 4;

/// Remalla los chunks marcados como `DirtyChunk` tras romper voxels.
///
/// Saca el remallado + collider (caro) del sistema de input y lo acota por
/// tiempo: varias roturas en el mismo chunk/frame se coalescen en un remallado,
/// y las ráfagas (herramientas rápidas, patrones) no causan un pico de frame.
pub fn remesh_dirty_chunks_system(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    // Sin `ChunkMeshTask`: si el mesh inicial sigue en vuelo, al llegar pisaría
    // este remallado con datos viejos. El chunk espera sucio hasta que llegue.
    dirty: Query<Entity, (With<DirtyChunk>, Without<ChunkMeshTask>)>,
    chunks: Query<&BaseChunk>,
    chunk_map: Res<ChunkMap>,
    mesh_query: Query<&Mesh3d>,
) {
    let start = std::time::Instant::now();

    for entity in dirty.iter() {
        if start.elapsed() >= std::time::Duration::from_millis(DIRTY_REMESH_BUDGET_MS) {
            break; // El resto conserva DirtyChunk y se remalla en frames siguientes
        }

        // Si ya no es un BaseChunk (despawneado / convertido a LOD), quitar marca
        let Ok(chunk) = chunks.get(entity) else {
            commands.entity(entity).remove::<DirtyChunk>();
            continue;
        };

        // Remesh con vecinos para eliminar seams
        let new_mesh = greedy_mesh_basechunk(chunk, &chunk_map, &chunks);

        // El collider sale de la capa COLISIONABLE, NO del mesh de render: este
        // incluye follaje y (en el manglar) agua, que deben poder atravesarse.
        // `update_chunk_colliders_system` lleva el cambio a Rapier si el chunk
        // está activo.
        match build_chunk_collider(chunk) {
            Some(collider) => {
                commands.entity(entity).insert(ChunkCollider(collider));
            }
            None => {
                commands
                    .entity(entity)
                    .remove::<(ChunkCollider, Collider)>();
            }
        }

        if mesh_query.contains(entity) {
            let water = if chunk.has_water() {
                let mesh = greedy_mesh_basechunk_water(chunk, &chunk_map, &chunks);
                (mesh.count_vertices() > 0).then(|| meshes.add(mesh))
            } else {
                None
            };
            commands.entity(entity).insert(PendingChunkMesh {
                mesh: meshes.add(new_mesh),
                water,
            });
        }

        commands.entity(entity).remove::<DirtyChunk>();
    }
}

#[cfg(test)]
mod remesh_tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    #[test]
    fn removing_last_voxel_stages_empty_mesh_and_keeps_live_handle() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.insert_resource(ChunkMap { chunks: default() });
        let mut chunk = BaseChunk {
            position: IVec3::ZERO,
            voxel_types: Box::new(
                [[[VoxelType::Air; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE],
            ),
        };
        chunk.voxel_types[1][1][1] = VoxelType::Stone;
        let mesh = crate::voxel::greedy_mesh_basechunk_simple(&chunk);
        let old = world.resource_mut::<Assets<Mesh>>().add(mesh);
        chunk.voxel_types[1][1][1] = VoxelType::Air;
        let entity = world.spawn((chunk, DirtyChunk, Mesh3d(old.clone()))).id();
        world
            .resource_mut::<ChunkMap>()
            .chunks
            .insert(IVec3::ZERO, entity);
        world.run_system_once(remesh_dirty_chunks_system).unwrap();
        assert_eq!(world.get::<Mesh3d>(entity).unwrap().id(), old.id());
        assert!(world.get::<DirtyChunk>(entity).is_none());
        let staged = world.get::<PendingChunkMesh>(entity).unwrap();
        let meshes = world.resource::<Assets<Mesh>>();
        assert_eq!(meshes.get(&staged.mesh).unwrap().count_vertices(), 0);
        assert!(meshes.get(&old).unwrap().count_vertices() > 0);
        // Empty replacement still has the exact layout needed by the live pipeline.
        let mut layouts = bevy::mesh::MeshVertexBufferLayouts::default();
        assert_eq!(
            meshes
                .get(&old)
                .unwrap()
                .get_mesh_vertex_buffer_layout(&mut layouts),
            meshes
                .get(&staged.mesh)
                .unwrap()
                .get_mesh_vertex_buffer_layout(&mut layouts)
        );
    }
}

#[cfg(test)]
mod drop_tests {
    use super::*;
    use crate::physics::rapier_integration::RapierVoxelDrop;
    use crate::voxel::update_chunk_colliders_system;
    use bevy::time::TimeUpdateStrategy;
    use bevy_rapier3d::prelude::*;
    use std::time::Duration;

    /// Suelo de piedra de 2 voxels; el chunk del origen lleva además un tronco
    /// macizo de radio 7 en el centro.
    fn floor_chunk(position: IVec3) -> BaseChunk {
        let mut chunk = BaseChunk {
            position,
            voxel_types: Box::new(
                [[[VoxelType::Air; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE],
            ),
        };
        for x in 0..BASE_CHUNK_SIZE {
            for z in 0..BASE_CHUNK_SIZE {
                let is_trunk = position == IVec3::ZERO
                    && (x as i32 - 16).pow(2) + (z as i32 - 16).pow(2) <= 49;
                chunk.voxel_types[x][0][z] = VoxelType::Stone;
                chunk.voxel_types[x][1][z] = VoxelType::Stone;
                if is_trunk {
                    chunk.voxel_types[x][2..].iter_mut().for_each(|row| row[z] = VoxelType::PineWood);
                }
            }
        }
        chunk
    }

    /// Un drop que nace dentro de la madera atraviesa el tronco (el collider es
    /// una malla hueca) y cae para siempre por debajo del suelo.
    #[test]
    fn chopped_wood_stays_above_the_ground() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            bevy::scene::ScenePlugin,
        ))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .add_plugins(RapierPhysicsPlugin::<NoUserData>::default())
        .init_resource::<VoxelDiffs>()
        .init_resource::<DropAssets>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_micros(16_667)))
        .add_systems(
            Update,
            (
                update_voxel_breaking_system,
                remesh_dirty_chunks_system,
                update_chunk_colliders_system,
            ),
        );
        let mut map = ChunkMap { chunks: default() };
        (0..9).map(|i| IVec3::new(i % 3 - 1, 0, i / 3 - 1)).for_each(|pos| {
            let chunk = floor_chunk(pos);
            let collider = build_chunk_collider(&chunk).unwrap();
            let entity = app
                .world_mut()
                .spawn((chunk, Transform::default(), ChunkCollider(collider.clone()), collider))
                .id();
            map.chunks.insert(pos, entity);
        });
        app.insert_resource(map);
        app.world_mut()
            .spawn((Player::default(), Tool::new(ToolType::Axe), Transform::from_xyz(3.1, 1.5, 1.6)));

        // Un hachazo cada medio segundo en la cara que ve el jugador (+X), siempre
        // en madera intacta: 3 columnas × 5 alturas.
        (0..15).for_each(|hit| {
            let surface = [IVec3::new(21, 0, 12), IVec3::new(22, 0, 16), IVec3::new(21, 0, 20)];
            app.world_mut().spawn(VoxelBreaking {
                chunk_pos: IVec3::ZERO,
                local_pos: surface[hit % 3] + IVec3::Y * (5 + 5 * (hit as i32 / 3)),
                progress: 1.0,
                break_time: 1.0,
            });
            (0..30).for_each(|_| app.update());
        });

        let mut drops = app.world_mut().query_filtered::<&Transform, With<RapierVoxelDrop>>();
        let heights: Vec<f32> = drops.iter(app.world()).map(|t| t.translation.y).collect();
        let lost = heights.iter().filter(|y| **y < 0.0).count();
        assert_eq!((heights.len(), lost), (15, 0));
    }
}
