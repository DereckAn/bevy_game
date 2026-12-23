//! Sauce llorón: tronco corto y nudoso con raíces, ramas en arco y cúpulas de
//! hojas de las que cuelgan cortinas atravesables, de verde vivo arriba a
//! verde azulado en las puntas.
//!
//! Se construye con bloques de `BLOCK` voxels: cortinas de 1 voxel de ancho
//! costarían ~4–5 veces más triángulos (cada hebra tiene sus propias caras).

use super::voxelize::{cell_hash, next_rand, rand01, Clip, TreeVoxel};
use crate::voxel::VoxelType;
use bevy::prelude::*;
use std::f32::consts::TAU;

/// Lado de los bloques, en voxels (20 cm).
const BLOCK: i32 = 2;
const BLOCK_F: f32 = BLOCK as f32;

/// Ninguna cortina baja de aquí (voxels sobre la base): no se clavan en el suelo.
const LOWEST_CURTAIN: f32 = 6.0;

/// Escribe un bloque entero, recortado.
fn add_block(cell: IVec3, voxel_type: VoxelType, clip: Clip, out: &mut Vec<TreeVoxel>) {
    let lo = (cell * BLOCK).max(clip.min);
    let hi = (cell * BLOCK + IVec3::splat(BLOCK - 1)).min(clip.max);
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                out.push(TreeVoxel { offset: IVec3::new(x, y, z), voxel_type });
            }
        }
    }
}

/// Bloques que tocan la caja `min..=max` (voxels) dentro del recorte.
fn block_range(min: Vec3, max: Vec3, clip: Clip) -> (IVec3, IVec3) {
    let block = IVec3::splat(BLOCK);
    let lo = (min / BLOCK_F).floor().as_ivec3().max(clip.min.div_euclid(block));
    let hi = (max / BLOCK_F).ceil().as_ivec3().min(clip.max.div_euclid(block));
    (lo, hi)
}

/// Rama o raíz de `start` a `end` que se afina de `radius.0` a `radius.1`.
fn add_limb(start: Vec3, end: Vec3, radius: (f32, f32), clip: Clip, out: &mut Vec<TreeVoxel>) {
    let thickest = radius.0.max(radius.1);
    let (lo, hi) = block_range(start.min(end) - thickest, start.max(end) + thickest, clip);
    let along = end - start;
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                let cell = IVec3::new(x, y, z);
                let p = (cell.as_vec3() + 0.5) * BLOCK_F;
                let t = ((p - start).dot(along) / along.length_squared()).clamp(0.0, 1.0);
                if p.distance(start + along * t) <= radius.0 + (radius.1 - radius.0) * t {
                    add_block(cell, VoxelType::Wood, clip, out);
                }
            }
        }
    }
}

/// Cúpula de hojas en la punta de una rama.
struct Dome {
    center: Vec3,
    radius: f32,
    rise: f32,
    /// Largo máximo de las cortinas.
    hang: f32,
    seed: u32,
}

fn add_dome(dome: &Dome, clip: Clip, out: &mut Vec<TreeVoxel>) {
    let side = Vec3::new(dome.radius, 0.0, dome.radius);
    let (lo, hi) = block_range(dome.center - side, dome.center + side, clip);
    for x in lo.x..=hi.x {
        for z in lo.z..=hi.z {
            let p = (Vec2::new(x as f32, z as f32) + 0.5) * BLOCK_F;
            let out_to_edge = p.distance(dome.center.xz()) / dome.radius; // 0 centro, 1 borde
            if out_to_edge > 1.0 {
                continue;
            }
            let hash = cell_hash(IVec3::new(x, 0, z), dome.seed);
            let luck = (hash % 1000) as f32 / 1000.0;
            let top = dome.center.y + dome.rise * (1.0 - out_to_edge * out_to_edge).sqrt();
            // Cortinas largas y desiguales en el borde; dentro, solo el techo.
            // Una de cada 16 es una liana que cuelga más.
            let length = if out_to_edge > 0.55 {
                let vine = if (hash >> 20) & 15 == 0 { 1.5 } else { 1.0 };
                dome.hang * (0.25 + 0.75 * luck * luck) * vine
            } else {
                dome.rise * (0.7 + 0.5 * luck)
            };
            let bottom = (top - length).max(LOWEST_CURTAIN);
            for y in (bottom / BLOCK_F) as i32..=(top / BLOCK_F) as i32 {
                let cell = IVec3::new(x, y, z);
                // Degradado de arriba abajo, con el borde entre tonos moteado.
                let speckle = (cell_hash(cell, dome.seed) % 100) as f32 / 250.0;
                let depth = (top - (y as f32 + 0.5) * BLOCK_F) / (dome.rise * 2.2) + speckle;
                let leaves = if depth < 0.45 {
                    VoxelType::WillowLeaves
                } else if depth < 0.95 {
                    VoxelType::WillowLeavesMid
                } else {
                    VoxelType::WillowLeavesDeep
                };
                add_block(cell, leaves, clip, out);
            }
        }
    }
}

/// Alcance horizontal de un sauce de `height` voxels (rama 0.39 + cúpula 0.18).
pub fn willow_reach(height: i32) -> i32 {
    (height as f32 * 0.57) as i32 + BLOCK
}

/// Sauce de `height` voxels en total.
pub fn willow_template(rng_seed: u32, height: i32, clip: Clip) -> Vec<TreeVoxel> {
    let rng = &mut (rng_seed | 1);
    let h = height as f32;
    let mut out = Vec::new();

    // Tronco inclinado y raíces en abanico; empiezan bajo tierra.
    let lean = rand01(rng) * TAU;
    let fork = Vec3::new(lean.cos() * h * 0.03, h * 0.34, lean.sin() * h * 0.03);
    add_limb(Vec3::NEG_Y * 4.0, fork, (h * 0.075, h * 0.05), clip, &mut out);
    for i in 0..6 {
        let angle = i as f32 * TAU / 6.0 + rand01(rng) * 0.6;
        let reach = h * (0.14 + 0.10 * rand01(rng));
        let tip = Vec3::new(angle.cos() * reach, -2.0, angle.sin() * reach);
        add_limb(Vec3::Y * h * 0.07, tip, (h * 0.045, h * 0.018), clip, &mut out);
    }

    // Ramas en espiral: las de abajo, largas; las de arriba, pegadas al centro.
    const LIMBS: u32 = 9;
    let first_angle = rand01(rng) * TAU;
    let domes: Vec<Dome> = (0..LIMBS)
        .map(|i| {
            let angle = first_angle + i as f32 * 2.4; // ángulo áureo: no se apilan
            let up = i as f32 / (LIMBS - 1) as f32;
            let reach = h * (0.34 - 0.25 * up + 0.05 * rand01(rng));
            let end = Vec3::new(angle.cos() * reach, h * (0.42 + 0.43 * up), angle.sin() * reach);
            let knee = fork.lerp(end, 0.5) + Vec3::Y * h * 0.05;
            add_limb(fork, knee, (h * 0.032, h * 0.022), clip, &mut out);
            add_limb(knee, end, (h * 0.022, h * 0.012), clip, &mut out);
            Dome {
                center: end,
                radius: h * (0.13 + 0.05 * rand01(rng)),
                rise: h * (0.08 + 0.03 * rand01(rng)),
                hang: h * (0.28 + 0.16 * rand01(rng) + 0.12 * up),
                seed: next_rand(rng),
            }
        })
        .collect();
    // Hojas después de la madera: al estampar, la madera gana los solapes.
    for dome in &domes {
        add_dome(dome, clip, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn willow_leaves_are_walk_through() {
        let willow = willow_template(5, 140, Clip::ALL);
        assert!(willow.iter().all(|v| v.voxel_type.is_collidable() == (v.voxel_type == VoxelType::Wood)));
    }
}
