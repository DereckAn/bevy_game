//! Pasto y flores: plantas ATRAVESABLES sobre las columnas de suelo del chunk.
//! Tufos cortos por todas partes, y manchas de pasto alto o de flores.
//!
//! A diferencia de los árboles (rejilla dispersa de celdas), el pasto es denso:
//! se decide por COLUMNA con un hash del mundo. Determinista → cada chunk
//! reconstruye el mismo pasto.

use crate::core::constants::BASE_CHUNK_SIZE;
use crate::core::{WorldKind, VOXEL_SIZE};
use crate::voxel::{BaseChunk, VoxelType};

/// Fracción de columnas de pasto que reciben un tufo.
const GRASS_DENSITY: f32 = 0.35;

/// Fracción de columnas de arena con un tufo seco DENTRO de un parche (el desierto
/// agrupa el pasto en manchas, no lo esparce parejo).
const DESERT_GRASS_DENSITY: f32 = 0.10;

/// Lado del parche de pasto de desierto, en voxels (~4 m con VOXEL_SIZE=0.1).
const DESERT_PATCH_SIZE: i32 = 20;

/// Fracción de parches que tienen pasto (el resto es arena pelada).
const DESERT_PATCH_COVERAGE: f32 = 0.15;

/// Lado de la rejilla de manchas de pasto alto y flores, en voxels (~4 m): como
/// máximo una mancha redonda por celda.
const MEADOW_CELL: i32 = 40;

/// Fracción de celdas con mancha de pasto alto / de flores.
const TALL_GRASS_COVERAGE: f32 = 0.16;
const FLOWER_COVERAGE: f32 = 0.16;

/// Fracción de columnas con planta dentro de su mancha.
const TALL_GRASS_DENSITY: f32 = 0.30;
const FLOWER_DENSITY: f32 = 0.10;

/// Altura máxima de estas plantas (pasto alto), en metros. El loader la usa para
/// no marcar como aire el chunk donde asoma la punta.
pub const MAX_GROUND_PLANT_M: f32 = 1.0;

/// Hash determinista por columna mundial + seed.
fn column_hash(wx: i32, wz: i32, seed: i32) -> u32 {
    let mut h = (wx as u32).wrapping_mul(0x9e37_79b9);
    h = (h ^ (wz as u32)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (seed as u32)).wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

/// Mancha de pradera que cubre una columna.
enum Meadow {
    TallGrass,
    Flowers(VoxelType),
}

/// Mancha en la que cae la columna, si alguna. Cada celda de la rejilla tiene como
/// máximo un círculo, con centro y radio al azar pero siempre dentro de la celda.
fn meadow_at(wx: i32, wz: i32, seed: i32) -> Option<Meadow> {
    let (cx, cz) = (wx.div_euclid(MEADOW_CELL), wz.div_euclid(MEADOW_CELL));
    let h = column_hash(cx, cz, seed ^ 0x5be0_cd19);
    let roll = (h & 0xff) as f32 / 255.0;
    if roll > TALL_GRASS_COVERAGE + FLOWER_COVERAGE {
        return None;
    }
    let radius = 10 + ((h >> 8) % 10) as i32; // 1–1.9 m
    let slack = (MEADOW_CELL - 2 * radius) as u32;
    let center_x = cx * MEADOW_CELL + radius + ((h >> 14) % slack) as i32;
    let center_z = cz * MEADOW_CELL + radius + ((h >> 20) % slack) as i32;
    if (wx - center_x).pow(2) + (wz - center_z).pow(2) > radius * radius {
        return None;
    }
    Some(if roll <= TALL_GRASS_COVERAGE {
        Meadow::TallGrass
    } else {
        Meadow::Flowers(match (h >> 26) % 3 {
            0 => VoxelType::RedFlower,
            1 => VoxelType::YellowFlower,
            _ => VoxelType::VioletFlower,
        })
    })
}

/// Planta de la columna: alto en voxels, material y, si es una flor, el de su
/// voxel superior. `None` si no crece nada.
fn plant_at(wx: i32, wz: i32, seed: i32, kind: WorldKind) -> Option<(i32, VoxelType, Option<VoxelType>)> {
    let h = column_hash(wx, wz, seed);
    let chance = (h & 0xff) as f32 / 255.0;
    let tuft = 1 + ((h >> 8) & 1) as i32; // 1 o 2 voxels

    if kind == WorldKind::Desert {
        // Pasto seco en parches (manchas), no parejo.
        let patch = column_hash(
            wx.div_euclid(DESERT_PATCH_SIZE),
            wz.div_euclid(DESERT_PATCH_SIZE),
            seed ^ 0x1234_5678,
        );
        let is_covered = (patch & 0xff) as f32 / 255.0 <= DESERT_PATCH_COVERAGE;
        return (is_covered && chance <= DESERT_GRASS_DENSITY)
            .then_some((tuft, VoxelType::DesertGrass, None));
    }

    match meadow_at(wx, wz, seed) {
        Some(Meadow::TallGrass) if chance <= TALL_GRASS_DENSITY => {
            Some((5 + ((h >> 8) % 6) as i32, VoxelType::Foliage, None)) // 0.5–1 m
        }
        Some(Meadow::Flowers(color)) if chance <= FLOWER_DENSITY => {
            Some((3 + ((h >> 8) % 3) as i32, VoxelType::Foliage, Some(color))) // 0.3–0.5 m
        }
        _ => (chance <= GRASS_DENSITY).then_some((tuft, VoxelType::Foliage, None)),
    }
}

/// Estampa las plantas del suelo. `height_at(x, z)` es la altura del terreno en
/// metros de la columna local: la superficie sale de ahí y no de los voxels del
/// chunk, así una planta que cruza el techo de un chunk sigue en el de arriba.
/// Solo escribe sobre aire, después de los árboles.
pub fn place_grass(
    chunk: &mut BaseChunk,
    height_at: impl Fn(usize, usize) -> f32,
    seed: i32,
    kind: WorldKind,
) {
    let surface_needed = match kind {
        WorldKind::Normal | WorldKind::Test | WorldKind::Benchmark => VoxelType::Grass,
        WorldKind::Desert => VoxelType::Sand,
        // Ni la nieve ni el fango tienen tufos.
        WorldKind::Ice | WorldKind::Mangrove => return,
    };
    let n = BASE_CHUNK_SIZE as i32;
    let origin = chunk.position * n;

    for lz in 0..n {
        for lx in 0..n {
            let (wx, wz) = (origin.x + lx, origin.z + lz);
            if kind == WorldKind::Benchmark && (wx as f32 * VOXEL_SIZE).abs() <= 3.0 {
                continue;
            }
            // Voxel sólido más alto: el último con `altura − y > 0`.
            let height = height_at(lx as usize, lz as usize);
            let surface_y = (height / VOXEL_SIZE).ceil() as i32 - 1;
            let depth = height - surface_y as f32 * VOXEL_SIZE;
            if VoxelType::from_depth(depth, depth, kind) != surface_needed {
                continue;
            }
            let Some((tall, stem, head)) = plant_at(wx, wz, seed, kind) else {
                continue;
            };
            for dy in 1..=tall {
                let ly = surface_y + dy - origin.y;
                if !(0..n).contains(&ly) {
                    continue; // le toca a otro chunk
                }
                let voxel = &mut chunk.voxel_types[lx as usize][ly as usize][lz as usize];
                if *voxel == VoxelType::Air {
                    *voxel = if dy == tall { head.unwrap_or(stem) } else { stem };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::*;

    fn flat_chunk(y: i32, height: f32) -> BaseChunk {
        let mut chunk = BaseChunk {
            voxel_types: Box::new([[[VoxelType::Air; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]; BASE_CHUNK_SIZE]),
            position: IVec3::new(0, y, 0),
        };
        place_grass(&mut chunk, |_, _| height, 1337, WorldKind::Normal);
        chunk
    }

    /// Suelo a 3.15 m: la superficie es el último voxel del chunk y=0, así que
    /// toda planta crece entera en el chunk de encima.
    #[test]
    fn plants_continue_into_the_chunk_above() {
        let above = flat_chunk(1, 3.15);
        assert!(above.voxel_types.iter().any(|x| x[0].contains(&VoxelType::Foliage)));
    }

    #[test]
    fn no_plant_is_taller_than_the_loader_margin() {
        let tallest = (0..400)
            .flat_map(|x| (0..400).map(move |z| (x, z)))
            .filter_map(|(x, z)| plant_at(x, z, 1337, WorldKind::Normal))
            .map(|(tall, ..)| tall)
            .max();
        assert_eq!(tallest, Some((MAX_GROUND_PLANT_M / VOXEL_SIZE).round() as i32));
    }

    #[test]
    fn meadows_grow_all_three_flower_colours() {
        let heads: Vec<_> = (0..1000)
            .flat_map(|x| (0..1000).map(move |z| (x, z)))
            .filter_map(|(x, z)| plant_at(x, z, 1337, WorldKind::Normal)?.2)
            .collect();
        let colours = [VoxelType::RedFlower, VoxelType::YellowFlower, VoxelType::VioletFlower];
        assert!(colours.iter().all(|c| heads.contains(c)));
    }
}
