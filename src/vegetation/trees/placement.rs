//! Colocación determinista de árboles: decide qué especie va en cada celda de
//! espaciado y la estampa en los chunks. También reporta al loader hasta qué
//! altura llega un árbol (para no marcar como "aire" los chunks que atraviesa).
//!
//! Todo es función pura de `(celda, seed)`, así cualquier chunk reconstruye los
//! mismos árboles → consistentes a través de bordes y regeneraciones.

use super::bush::bush_template;
use super::cactus::cactus_template;
use super::mangrove::mangrove_template;
use super::oak::oak_template;
use super::pine::pine_template;
use super::realistic_oak::realistic_oak_template;
use super::small::tree_template;
use super::white_tree::{snowy_pine_template, white_birch_template};
use crate::core::constants::{BASE_CHUNK_SIZE, SEA_LEVEL_M, VOXEL_SIZE};
use crate::core::WorldKind;
use crate::voxel::{BaseChunk, BiomeGenerator, VoxelType};
use bevy::prelude::*;

/// Tamaño de la celda de espaciado (en voxels). Como máximo un árbol por celda.
pub const TREE_CELL_SIZE: i32 = 12;

/// Probabilidad (0..1) de que una celda contenga un árbol.
const TREE_PROBABILITY: f32 = 0.45;

/// Lado (en celdas) del bloque que reparte un roble realista. 8 celdas = 96
/// voxels ≈ 9.6 m ≈ el diámetro de su copa, así las copas se tocan sin fundirse.
/// Debe ser 8: la celda elegida dentro del bloque se saca con máscaras `& 0x7`.
const OAK_BLOCK_CELLS: i32 = 8;

/// Alcance horizontal máximo de CUALQUIER especie (voxels): el radio del escaneo
/// de celdas. Debe ser >= el `canopy_reach()` más grande, o las ramas de un árbol
/// cuya base cae fuera del chunk nunca se estampan y la copa sale cortada en
/// plano por el borde del chunk.
///
/// Solo acota el bucle de celdas (hashes baratos); cada árbol se descarta después
/// con su propio `canopy_reach()`, así que las especies estrechas no pagan por la
/// anchura del roble realista.
pub const MAX_CANOPY_RADIUS: i32 = 48;

/// Tipo de árbol: arbusto pequeño (esfera) o pino grande (cónico, con ramas).
#[derive(Clone, Copy, PartialEq)]
pub enum TreeKind {
    Small,
    Pine,
    Oak,
    Bush,
    Cactus,
    SnowyPine,
    WhiteBirch,
    Mangrove,
    /// Roble con geometría realista (ramas curvas, dominancia apical, copa
    /// perforada por ruido). Ver `realistic_oak.rs`.
    RealisticOak,
}

/// Un árbol candidato: su columna (x,z) en VOXELS de mundo y su forma.
pub struct TreeInstance {
    pub world_x: i32,
    pub world_z: i32,
    pub kind: TreeKind,
    pub trunk_height: i32,
    pub canopy_radius: i32,
    pub rng_seed: u32, // para variar la forma de cada pino (ramas + mechón)
}

impl TreeInstance {
    /// Altura del árbol SOBRE su base, en voxels (cima del follaje).
    pub fn height(&self) -> i32 {
        match self.kind {
            TreeKind::Small => self.trunk_height + self.canopy_radius,
            TreeKind::Pine => self.trunk_height + 2, // mechón en la punta
            TreeKind::Oak => self.trunk_height + self.trunk_height / 2,
            TreeKind::Bush => self.canopy_radius, // cúpula de radio = altura
            TreeKind::Cactus => self.trunk_height + 3, // cuerpo + brazos que suben
            TreeKind::SnowyPine => self.trunk_height + 2, // mechón en la punta, como el pino
            TreeKind::WhiteBirch => self.trunk_height + self.canopy_radius,
            TreeKind::Mangrove => self.trunk_height + self.canopy_radius,
            // La plantilla mide ~1.82x el tronco; x2 sobreestima a propósito.
            // Sobreestimar solo mantiene cargado un chunk que quizá esté vacío;
            // subestimar DECAPITA el árbol (el loader lo marcaría como aire).
            TreeKind::RealisticOak => self.trunk_height * 2,
        }
    }

    /// Alcance horizontal de este árbol sobre su base, en voxels: hasta dónde
    /// pueden llegar sus ramas y hojas en XZ.
    ///
    /// El escaneo de celdas usa [`MAX_CANOPY_RADIUS`] (el máximo de todas las
    /// especies) y luego descarta con esto, así que un arbusto no cuesta lo que
    /// un roble realista.
    pub fn canopy_reach(&self) -> i32 {
        match self.kind {
            TreeKind::Small | TreeKind::Bush => self.canopy_radius + 1,
            TreeKind::Cactus => 4,
            // Ramificadas: medido sobre la plantilla, no es `canopy_radius`.
            TreeKind::Pine | TreeKind::Oak | TreeKind::SnowyPine => 24,
            TreeKind::WhiteBirch => self.canopy_radius + 2,
            TreeKind::Mangrove => self.canopy_radius + 2,
            TreeKind::RealisticOak => MAX_CANOPY_RADIUS,
        }
    }
}

/// Hash determinista de una celda + seed -> u32 bien mezclado.
fn hash_cell(cell_x: i32, cell_z: i32, seed: i32) -> u32 {
    let mut h = (cell_x as u32).wrapping_mul(0x9e37_79b9);
    h = (h ^ (cell_z as u32)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (seed as u32)).wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

/// Decide de forma DETERMINISTA si la celda `(cell_x, cell_z)` tiene un árbol.
///
/// Devuelve `Some(TreeInstance)` (posición con jitter dentro de la celda + forma)
/// o `None`. Función PURA de `(cell, seed)`: cualquier chunk que pregunte por la
/// misma celda obtiene el mismo resultado → árboles consistentes en los bordes.
pub fn tree_in_cell(cell_x: i32, cell_z: i32, seed: i32, kind: WorldKind) -> Option<TreeInstance> {
    if kind == WorldKind::Benchmark {
        let tree = tree_in_cell(cell_x, cell_z, seed, WorldKind::Test)?;
        // Account for the complete canopy, not just trunk positions.
        let edge = (tree.world_x.abs() - tree.canopy_reach()) as f32 * VOXEL_SIZE;
        return (edge > 4.0).then_some(tree);
    }
    // Mapa de pruebas: cada celda toma las especies de uno de los 4 mundos, y si
    // no sale árbol prueba otra vez con otra sal → todas mezcladas y más densas.
    if kind == WorldKind::Test {
        const KINDS: [WorldKind; 4] = [
            WorldKind::Normal,
            WorldKind::Desert,
            WorldKind::Ice,
            WorldKind::Mangrove,
        ];
        let pick = |salt: i32| KINDS[(hash_cell(cell_x, cell_z, seed ^ salt) % 4) as usize];
        let second_seed = seed ^ 0x7a3c_51e9;
        return tree_in_cell(cell_x, cell_z, seed, pick(0x1b87_3593))
            .or_else(|| tree_in_cell(cell_x, cell_z, second_seed, pick(0x4cf5_ad43)));
    }

    let h = hash_cell(cell_x, cell_z, seed);

    // Bits 0–11 → probabilidad. Si no pasa, no hay árbol en esta celda.
    let p = (h & 0xfff) as f32 / 0xfff as f32;
    if p > TREE_PROBABILITY {
        return None;
    }

    let jitter_x = ((h >> 12) & 0xff) as i32 % TREE_CELL_SIZE;
    let jitter_z = ((h >> 20) & 0xff) as i32 % TREE_CELL_SIZE;
    let world_x = cell_x * TREE_CELL_SIZE + jitter_x;
    let world_z = cell_z * TREE_CELL_SIZE + jitter_z;

    // Segundo hash con "sal" → bits independientes para tipo y forma del pino.
    let h2 = hash_cell(cell_x, cell_z, seed ^ 0x5f37_59df);

    // Desierto: solo cactus y arbustos, y más dispersos (conserva ~1/4 de las
    // celdas que ya pasaron la probabilidad base).
    if kind == WorldKind::Desert {
        if (h2 >> 4) & 0x3 != 0 {
            return None;
        }
        if h2 % 3 == 0 {
            if !crate::vegetation::config::ENABLE_BUSHES {
                return None;
            }
            let canopy_radius = 3 + ((h2 >> 8) % 3) as i32; // 3..=5
            return Some(TreeInstance {
                world_x,
                world_z,
                kind: TreeKind::Bush,
                trunk_height: 0,
                canopy_radius,
                rng_seed: h2,
            });
        }
        if !crate::vegetation::config::ENABLE_TREES {
            return None;
        }
        let trunk_height = 8 + ((h2 >> 8) % 7) as i32; // 8..=14
        return Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::Cactus,
            trunk_height,
            canopy_radius: 0,
            rng_seed: h2,
        });
    }

    // Helado: mezcla de pinos nevados (cónicos) y abedules blancos (esbeltos).
    if kind == WorldKind::Ice {
        if !crate::vegetation::config::ENABLE_TREES {
            return None;
        }
        if h2 % 2 == 0 {
            let trunk_height = 40 + ((h2 >> 8) % 20) as i32; // 40..=59
            return Some(TreeInstance {
                world_x,
                world_z,
                kind: TreeKind::SnowyPine,
                trunk_height,
                canopy_radius: 0,
                rng_seed: h2,
            });
        }
        let trunk_height = 40 + ((h2 >> 8) % 21) as i32; // 40..=60 (mucho más alto)
        let canopy_radius = 4 + ((h2 >> 8) % 3) as i32; // 4..=6 (copa más grande)
        return Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::WhiteBirch,
            trunk_height,
            canopy_radius,
            rng_seed: h2,
        });
    }

    // Manglar: solo mangles. La franja de marea (cerca del nivel del mar) la
    // decide `place_trees` con la altura real de la columna.
    if kind == WorldKind::Mangrove {
        if !crate::vegetation::config::ENABLE_TREES {
            return None;
        }

        // Roble realista: como máximo UNO por bloque de `OAK_BLOCK_CELLS`² celdas
        // (~9.6 m). Su copa mide ~9.6 m de diámetro y `TREE_CELL_SIZE` separa las
        // celdas solo 1.2 m: una por celda fundiría el bioma en una masa verde.
        // La celda concreta del bloque sale del hash del bloque, así solo una de
        // las 64 planta el roble.
        let hb = hash_cell(
            cell_x.div_euclid(OAK_BLOCK_CELLS),
            cell_z.div_euclid(OAK_BLOCK_CELLS),
            seed ^ 0x2f9e_c1d3,
        );
        if cell_x.rem_euclid(OAK_BLOCK_CELLS) == (hb & 0x7) as i32
            && cell_z.rem_euclid(OAK_BLOCK_CELLS) == ((hb >> 3) & 0x7) as i32
        {
            return Some(TreeInstance {
                world_x,
                world_z,
                kind: TreeKind::RealisticOak,
                trunk_height: 40 + ((hb >> 8) % 16) as i32, // 40..=55
                canopy_radius: 0,                           // la plantilla no lo usa
                rng_seed: hb,
            });
        }

        let trunk_height = 15 + ((h2 >> 8) % 10) as i32; // 15..=24 (bajo y ancho)
        return Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::Mangrove,
            trunk_height,
            canopy_radius: 6,
            rng_seed: h2,
        });
    }

    if h2 % 6 == 0 {
        // pino (igual que antes)
        if !crate::vegetation::config::ENABLE_TREES {
            return None;
        }
        let trunk_height = 40 + ((h2 >> 8) % 20) as i32; // 40..=59
        Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::Pine,
            trunk_height,
            canopy_radius: 0,
            rng_seed: h2,
        })
    } else if h2 % 6 == 1 {
        // roble
        if !crate::vegetation::config::ENABLE_TREES {
            return None;
        }
        let trunk_height = 28 + ((h2 >> 8) % 14) as i32; // 28..=41
        Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::Oak,
            trunk_height,
            canopy_radius: 0,
            rng_seed: h2,
        })
    } else if h2 % 6 == 2 {
        // arbusto (follaje atravesable)
        if !crate::vegetation::config::ENABLE_BUSHES {
            return None;
        }
        let canopy_radius = 3 + ((h2 >> 8) % 3) as i32; // 3..=5
        Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::Bush,
            trunk_height: 0,
            canopy_radius,
            rng_seed: h2,
        })
    } else {
        // árbol pequeño
        if !crate::vegetation::config::ENABLE_TREES {
            return None;
        }
        let trunk_height = 4 + ((h >> 28) & 0x3) as i32;
        let canopy_radius = 2 + ((h >> 30) & 0x1) as i32;
        Some(TreeInstance {
            world_x,
            world_z,
            kind: TreeKind::Small,
            trunk_height,
            canopy_radius,
            rng_seed: h2,
        })
    }
}

/// ¿Puede este árbol tocar el chunk cuyo origen en voxels es `origin` y cuyo lado
/// es `n`? Compara la caja XZ del árbol (su base ± [`TreeInstance::canopy_reach`])
/// con la del chunk.
fn reaches_chunk(tree: &TreeInstance, origin: IVec3, n: i32) -> bool {
    let r = tree.canopy_reach();
    tree.world_x + r >= origin.x
        && tree.world_x - r < origin.x + n
        && tree.world_z + r >= origin.z
        && tree.world_z - r < origin.z + n
}

/// Estampa en `chunk` los árboles deterministas que caen dentro de él.
///
/// Recorre las celdas de espaciado que se solapan con el chunk (expandido por el
/// alcance de copa), calcula cada árbol con `tree_in_cell`, obtiene la altura de
/// su columna con `biome` (función pura → vale también para columnas fuera del
/// chunk) y escribe los voxels de la plantilla que caen DENTRO de este chunk.
/// Solo escribe sobre aire, para no perforar el terreno.
pub fn place_trees(chunk: &mut BaseChunk, biome: &mut BiomeGenerator, seed: i32) {
    let n = BASE_CHUNK_SIZE as i32;

    // Origen del chunk en voxels de mundo.
    let origin = chunk.position * n;

    // Rango de celdas que pueden alcanzar este chunk en XZ (expandido por la copa).
    let r = MAX_CANOPY_RADIUS;
    let cell_x_min = (origin.x - r).div_euclid(TREE_CELL_SIZE);
    let cell_x_max = (origin.x + n - 1 + r).div_euclid(TREE_CELL_SIZE);
    let cell_z_min = (origin.z - r).div_euclid(TREE_CELL_SIZE);
    let cell_z_max = (origin.z + n - 1 + r).div_euclid(TREE_CELL_SIZE);

    let kind = biome.kind();
    for cell_x in cell_x_min..=cell_x_max {
        for cell_z in cell_z_min..=cell_z_max {
            let Some(tree) = tree_in_cell(cell_x, cell_z, seed, kind) else {
                continue;
            };

            // El escaneo abarca la especie MÁS ancha; descarta ya los árboles cuyo
            // propio alcance no llega a este chunk, antes de construir su
            // plantilla. Sin esto, subir `MAX_CANOPY_RADIUS` haría que cada chunk
            // generase plantillas de árboles a 50 voxels que no le tocan.
            if !reaches_chunk(&tree, origin, n) {
                continue;
            }

            // Altura de la superficie en la columna del árbol (metros → voxels).
            let world_x_m = tree.world_x as f32 * VOXEL_SIZE;
            let world_z_m = tree.world_z as f32 * VOXEL_SIZE;
            let surface_m = biome.generate_height(world_x_m, world_z_m);

            // Los mangles solo crecen en la franja de marea: la orilla y la tierra
            // baja junto al agua (así la copa emerge sobre el agua). Fuera de ella
            // (agua profunda o tierra alta interior) se descartan.
            // En el mapa de pruebas no hay costa: crecen en cualquier suelo.
            if tree.kind == TreeKind::Mangrove
                && kind != WorldKind::Test
                && kind != WorldKind::Benchmark
                && (surface_m < SEA_LEVEL_M - 0.5 || surface_m > SEA_LEVEL_M + 1.2)
            {
                continue;
            }

            // El roble realista es lo contrario: solo en la tierra seca, POR ENCIMA
            // de la franja de marea, donde el mangle ya no crece. Así el manglar
            // queda con mangles en la orilla y robles en los islotes secos.
            if tree.kind == TreeKind::RealisticOak && surface_m <= SEA_LEVEL_M + 1.2 {
                continue;
            }

            let surface_voxel_y = (surface_m / VOXEL_SIZE).floor() as i32;

            // Base = el voxel justo SOBRE el suelo (donde arranca el tronco).
            let base = IVec3::new(tree.world_x, surface_voxel_y + 1, tree.world_z);

            let template = match tree.kind {
                TreeKind::Small => tree_template(tree.trunk_height, tree.canopy_radius),
                TreeKind::Pine => pine_template(tree.rng_seed, tree.trunk_height),
                TreeKind::Oak => oak_template(tree.rng_seed, tree.trunk_height),
                TreeKind::Bush => {
                    let bush_type = if kind == WorldKind::Desert {
                        VoxelType::DesertBush
                    } else {
                        VoxelType::Bush
                    };
                    bush_template(tree.canopy_radius, bush_type)
                }
                TreeKind::Cactus => cactus_template(tree.rng_seed, tree.trunk_height),
                TreeKind::SnowyPine => snowy_pine_template(tree.rng_seed, tree.trunk_height),
                TreeKind::WhiteBirch => white_birch_template(tree.trunk_height, tree.canopy_radius),
                TreeKind::Mangrove => mangrove_template(tree.rng_seed, tree.trunk_height),
                // Se genera ya RECORTADO a este chunk: su copa solapa ~22 chunks y
                // construirla entera cada vez serían ~16k voxels para tirar el 95%.
                TreeKind::RealisticOak => realistic_oak_template(
                    tree.rng_seed,
                    tree.trunk_height,
                    origin - base,
                    origin + IVec3::splat(n - 1) - base,
                ),
            };
            for tv in template {
                let world = base + tv.offset;
                let local = world - origin;

                // ¿Cae este voxel dentro de ESTE chunk?
                if local.x < 0
                    || local.x >= n
                    || local.y < 0
                    || local.y >= n
                    || local.z < 0
                    || local.z >= n
                {
                    continue;
                }

                let (lx, ly, lz) = (local.x as usize, local.y as usize, local.z as usize);
                // Solo sobre aire: no perforamos el terreno ya generado.
                if chunk.voxel_types[lx][ly][lz] == VoxelType::Air {
                    chunk.voxel_types[lx][ly][lz] = tv.voxel_type;
                }
            }
        }
    }
}

/// Y de voxel más alto alcanzado por algún árbol cuya base cae en la huella XZ de
/// este chunk (expandida por el alcance horizontal). `None` si no hay árboles.
///
/// El loader lo consulta para NO marcar como "aire" un chunk que un árbol cruza.
pub fn tree_ceiling_for_chunk(
    chunk_pos: IVec3,
    biome: &mut BiomeGenerator,
    seed: i32,
) -> Option<i32> {
    let n = BASE_CHUNK_SIZE as i32;
    let origin = chunk_pos * n;
    let r = MAX_CANOPY_RADIUS;
    let cell_x_min = (origin.x - r).div_euclid(TREE_CELL_SIZE);
    let cell_x_max = (origin.x + n - 1 + r).div_euclid(TREE_CELL_SIZE);
    let cell_z_min = (origin.z - r).div_euclid(TREE_CELL_SIZE);
    let cell_z_max = (origin.z + n - 1 + r).div_euclid(TREE_CELL_SIZE);

    let kind = biome.kind();
    let mut ceiling: Option<i32> = None;
    for cell_x in cell_x_min..=cell_x_max {
        for cell_z in cell_z_min..=cell_z_max {
            let Some(tree) = tree_in_cell(cell_x, cell_z, seed, kind) else {
                continue;
            };
            if !reaches_chunk(&tree, origin, n) {
                continue;
            }
            let wx_m = tree.world_x as f32 * VOXEL_SIZE;
            let wz_m = tree.world_z as f32 * VOXEL_SIZE;
            let surface_voxel_y = (biome.generate_height(wx_m, wz_m) / VOXEL_SIZE).floor() as i32;
            let top = surface_voxel_y + 1 + tree.height();
            ceiling = Some(ceiling.map_or(top, |c| c.max(top)));
        }
    }
    ceiling
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::WorldSeed;

    /// El bioma manglar tiene que plantar robles realistas de verdad: entre el
    /// filtro de probabilidad y el bloque de `OAK_BLOCK_CELLS`² es fácil que la
    /// combinación no deje pasar ninguno y el bioma salga pelado.
    #[test]
    fn mangrove_biome_places_realistic_oaks() {
        let oaks = (-40..40)
            .flat_map(|cx| (-40..40).map(move |cz| (cx, cz)))
            .filter_map(|(cx, cz)| tree_in_cell(cx, cz, 1234, WorldKind::Mangrove))
            .filter(|t| t.kind == TreeKind::RealisticOak)
            .count();
        assert!(oaks > 0);
    }

    /// Un roble por bloque como máximo: si el gate del bloque se rompiera, cada
    /// celda plantaría uno y las copas (46 voxels de radio) se fundirían.
    #[test]
    fn realistic_oaks_are_sparser_than_mangroves() {
        let cells: Vec<_> = (-40..40)
            .flat_map(|cx| (-40..40).map(move |cz| (cx, cz)))
            .filter_map(|(cx, cz)| tree_in_cell(cx, cz, 1234, WorldKind::Mangrove))
            .collect();
        let oaks = cells
            .iter()
            .filter(|t| t.kind == TreeKind::RealisticOak)
            .count();
        let mangroves = cells
            .iter()
            .filter(|t| t.kind == TreeKind::Mangrove)
            .count();
        assert!(
            mangroves > oaks * 20,
            "{mangroves} mangles vs {oaks} robles"
        );
    }

    /// El escaneo de celdas debe cubrir a la especie más ancha, o sus ramas nunca
    /// se estampan en los chunks lejanos y la copa sale cortada en plano.
    #[test]
    fn scan_radius_covers_the_widest_species() {
        let widest = TreeInstance {
            world_x: 0,
            world_z: 0,
            kind: TreeKind::RealisticOak,
            trunk_height: 55,
            canopy_radius: 0,
            rng_seed: 1,
        };
        assert!(widest.canopy_reach() <= MAX_CANOPY_RADIUS);
    }

    /// El mapa de pruebas debe mezclar las especies de los 4 mundos.
    #[test]
    fn test_map_plants_every_species() {
        let trees: Vec<_> = (-40..40)
            .flat_map(|cx| (-40..40).map(move |cz| (cx, cz)))
            .filter_map(|(cx, cz)| tree_in_cell(cx, cz, WorldSeed::TEST.0, WorldKind::Test))
            .map(|t| t.kind)
            .collect();
        let all = [
            TreeKind::Small,
            TreeKind::Pine,
            TreeKind::Oak,
            TreeKind::Bush,
            TreeKind::Cactus,
            TreeKind::SnowyPine,
            TreeKind::WhiteBirch,
            TreeKind::Mangrove,
            TreeKind::RealisticOak,
        ];
        assert!(all.iter().all(|kind| trees.contains(kind)));
    }

    /// Más árboles que el mundo normal con la misma semilla.
    #[test]
    fn test_map_is_denser_than_normal() {
        let count = |kind| {
            (-40..40)
                .flat_map(|cx| (-40..40).map(move |cz| (cx, cz)))
                .filter_map(|(cx, cz)| tree_in_cell(cx, cz, WorldSeed::TEST.0, kind))
                .count()
        };
        assert!(count(WorldKind::Test) > count(WorldKind::Normal));
    }
}

#[cfg(test)]
mod benchmark_lane_tests {
    use super::*;
    #[test]
    fn trees_and_canopies_stay_outside_lane() {
        let mut count = 0;
        for z in -200..20 {
            for x in -35..35 {
                if let Some(tree) = tree_in_cell(x, z, 1337, WorldKind::Benchmark) {
                    assert!((tree.world_x.abs() - tree.canopy_reach()) as f32 * VOXEL_SIZE > 4.0);
                    count += 1;
                }
            }
        }
        assert!(count > 100);
    }
}
