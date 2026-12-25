//! Sistema de chunks dinamicos
//! Chunks base de 32³ con generacion de terreno optimizada
//! Incluye sistema de biomas con montañas, valles, llanuras, etc.

use crate::core::{WorldKind, BASE_CHUNK_SIZE, SEA_LEVEL_M, VOXEL_SIZE};
use crate::vegetation::trees::place_trees;
use crate::voxel::{TerrainGenerator, VoxelType};
use bevy::prelude::*;
use std::collections::HashMap;

/// Chunk base de 32³ (usa heap para evitar stack overflow)
#[derive(Component, Clone)]
pub struct BaseChunk {
    pub voxel_types: Box<[[[VoxelType; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]>,
    pub position: IVec3,
}

impl BaseChunk {
    /// Aplica los diffs del jugador encima del terreno procedural.
    ///
    /// Cada entrada (local_pos → tipo) sobrescribe un voxel ya generado desde
    /// el seed.
    pub fn apply_diffs(&mut self, diffs: &HashMap<IVec3, VoxelType>) {
        for (local_pos, voxel_type) in diffs {
            let x = local_pos.x as usize;
            let y = local_pos.y as usize;
            let z = local_pos.z as usize;

            self.voxel_types[x][y][z] = *voxel_type;
        }
    }

    pub fn new(position: IVec3, seed: i32, kind: WorldKind) -> Self {
        let mut chunk = Self {
            voxel_types: Box::new(
                [[[VoxelType::Air; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE],
            ),
            position,
        };

        // Generar terreno usando la versión optimizada con biomas
        chunk.generate_terrain(seed, kind);
        chunk
    }

    /// ¿Hay algún voxel de agua en el chunk? Un escaneo lineal (32³ comparaciones
    /// de un byte) para descartar el pase de mallado del agua, que es órdenes de
    /// magnitud más caro y en un bioma seco siempre devuelve una malla vacía.
    pub fn has_water(&self) -> bool {
        self.voxel_types
            .iter()
            .flatten()
            .flatten()
            .any(|vt| vt.is_water())
    }

    /// Generación de terreno con biomas
    /// Combina FastNoiseLite + Sistema de Biomas
    /// Optimizado: calcula heightmap una vez por columna XZ (33x33 = 1,089 evaluaciones)
    /// en lugar de por cada voxel (33³ = 35,937 evaluaciones)
    pub fn generate_terrain(&mut self, seed: i32, kind: WorldKind) {
        let chunk_pos = self.position;

        // Crear generador de terreno UNA VEZ para todo el chunk
        let mut terrain_gen = TerrainGenerator::new(seed, kind);

        // Paso 1: Calcular heightmap 2D (solo XZ, una vez por columna)
        let grid = BASE_CHUNK_SIZE + 1;
        let mut heightmap = vec![0.0f32; grid * grid];

        for z in 0..grid {
            for x in 0..grid {
                let world_x = (chunk_pos.x * BASE_CHUNK_SIZE as i32 + x as i32) as f32 * VOXEL_SIZE;
                let world_z = (chunk_pos.z * BASE_CHUNK_SIZE as i32 + z as i32) as f32 * VOXEL_SIZE;
                heightmap[x + z * grid] = terrain_gen.biome_gen.generate_height(world_x, world_z);
            }
        }

        // Paso 2: tipos de voxel a partir de la profundidad.
        self.fill_terrain(&heightmap, kind);

        // Paso 3: decoración determinista — estampar árboles/arbustos.
        if crate::vegetation::config::ENABLE_TREES || crate::vegetation::config::ENABLE_BUSHES {
            place_trees(self, &mut terrain_gen.biome_gen, seed);
        }

        // Paso 4: pasto y flores (atravesables) sobre las columnas de suelo.
        if crate::vegetation::config::ENABLE_GRASS {
            crate::vegetation::grass::place_grass(self, |x, z| heightmap[x + z * grid], seed, kind);
        }
    }

    /// Rellena los voxels a partir del heightmap 33×33 (`x + z * 33`).
    ///
    /// Se clasifican por PROFUNDIDAD bajo la superficie (pasto/tierra/piedra), no
    /// por altura absoluta, para que la superficie siempre sea excavable.
    ///
    /// Secuencial a propósito: cada chunk ya se genera en su propia tarea de fondo,
    /// y repartir uno solo entre hilos costaba más que rellenarlo.
    fn fill_terrain(&mut self, heightmap: &[f32], kind: WorldKind) {
        let grid = BASE_CHUNK_SIZE + 1;
        let bottom = self.position.y * BASE_CHUNK_SIZE as i32;

        for (x, slice) in self.voxel_types.iter_mut().enumerate() {
            for (y, row) in slice.iter_mut().enumerate() {
                let world_y = (bottom + y as i32) as f32 * VOXEL_SIZE;
                // Manglar: rellena de agua el aire por debajo del nivel del mar
                // (lagunas costeras + cauces de río tallados por el terreno).
                let is_flooded = kind == WorldKind::Mangrove && world_y < SEA_LEVEL_M;

                for (z, voxel) in row.iter_mut().enumerate() {
                    let depth = heightmap[x + z * grid] - world_y;
                    *voxel = match VoxelType::from_depth(depth, depth, kind) {
                        VoxelType::Air if is_flooded => VoxelType::Water,
                        voxel_type => voxel_type,
                    };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chunk en y=0 rellenado con suelo a 0 m, salvo la columna (3, 7), a 2 m.
    fn chunk_with_one_pillar(kind: WorldKind) -> BaseChunk {
        let grid = BASE_CHUNK_SIZE + 1;
        let mut heightmap = vec![0.0; grid * grid];
        heightmap[3 + 7 * grid] = 2.0;
        let mut chunk = BaseChunk {
            voxel_types: Box::new(
                [[[VoxelType::Air; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE],
            ),
            position: IVec3::ZERO,
        };
        chunk.fill_terrain(&heightmap, kind);
        chunk
    }

    #[test]
    fn each_column_follows_its_own_height() {
        let chunk = chunk_with_one_pillar(WorldKind::Normal);
        let solid: Vec<_> = (0..BASE_CHUNK_SIZE)
            .flat_map(|x| (0..BASE_CHUNK_SIZE).map(move |z| (x, z)))
            .filter(|&(x, z)| chunk.voxel_types[x][10][z] != VoxelType::Air)
            .collect();
        assert_eq!(solid, [(3, 7)]);
    }

    #[test]
    fn mangrove_water_stops_at_sea_level() {
        let chunk = chunk_with_one_pillar(WorldKind::Mangrove);
        let column: Vec<_> = (8..12).map(|y| chunk.voxel_types[0][y][0].is_water()).collect();
        assert_eq!(column, [true, true, false, false]);
    }

    #[test]
    fn only_the_mangrove_floods_low_ground() {
        assert!(!chunk_with_one_pillar(WorldKind::Normal).has_water());
    }
}
