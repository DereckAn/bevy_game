//! Abedul de bloques: tronco blanco con bandas oscuras y raíces, ramas que suben
//! en escalera y copa de cajas verdes con la base en sombra. Mismo estilo de
//! cajas para los arbustos frondosos.

use super::voxelize::{cell_hash, next_rand, rand01, voxelize_segment, Clip, Segment, TreeVoxel};
use crate::voxel::VoxelType;
use bevy::prelude::*;
use std::f32::consts::TAU;

/// Materiales de una caja de follaje: cuerpo, base en sombra y motas (con su
/// frecuencia, de 0 a 1000).
#[derive(Clone, Copy)]
struct Foliage {
    body: VoxelType,
    shade: VoxelType,
    speck: VoxelType,
    speck_chance: u32,
}

/// Versiones del abedul, todas del mismo `rng_seed`.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// Copa alta y estrecha.
    Column,
    /// Copa baja y ancha.
    Broad,
    /// Dos troncos desde la misma base, uno más bajo.
    Twin,
}

/// Caja de follaje centrada en `center`. La capa inferior va en sombra, con un
/// borde irregular hacia arriba.
fn add_box(center: Vec3, half: Vec3, foliage: Foliage, seed: u32, clip: Clip, out: &mut Vec<TreeVoxel>) {
    let lo = (center - half).round().as_ivec3();
    let hi = (center + half).round().as_ivec3();
    let shade = 1 + (hi.y - lo.y) / 10;
    let (from, to) = (lo.max(clip.min), hi.min(clip.max));
    for x in from.x..=to.x {
        for z in from.z..=to.z {
            // Dientes de 2 voxels de ancho, para que se lean de lejos.
            let tooth = cell_hash(IVec3::new(x.div_euclid(2), lo.y, z.div_euclid(2)), seed) % 4 == 0;
            let shade_top = lo.y + shade + if tooth { shade } else { 0 };
            for y in from.y..=to.y {
                let offset = IVec3::new(x, y, z);
                let voxel_type = if y < shade_top {
                    foliage.shade
                } else if cell_hash(offset.div_euclid(IVec3::splat(2)), seed) % 1000 < foliage.speck_chance {
                    foliage.speck
                } else {
                    foliage.body
                };
                out.push(TreeVoxel { offset, voxel_type });
            }
        }
    }
}

/// Tronco con raíces y bandas de corteza oscura.
fn add_trunk(foot: Vec3, height: f32, half_width: i32, rng: &mut u32, out: &mut Vec<TreeVoxel>) {
    let base = foot.round().as_ivec3();
    let top = height as i32;
    // Cada banda rodea un lado del tronco, no todo: (altura, grosor, dirección).
    let bands: Vec<(i32, i32, IVec3)> = (0..top / 6)
        .map(|_| {
            let y = 3 + (rand01(rng) * (top - 3) as f32) as i32;
            let sides = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
            (y, 2 + (next_rand(rng) % 4) as i32, sides[next_rand(rng) as usize % 4])
        })
        .collect();
    // Empieza bajo tierra para no flotar en las cuestas.
    for y in -4..=top {
        // Raíces: al ras del suelo el tronco se abre en cruz.
        let flare = if y <= 0 { 3 } else if y == 1 { 1 } else { 0 };
        let r = half_width + flare;
        for x in -r..=r {
            for z in -r..=r {
                let is_core = x.abs() + z.abs() <= half_width * 2 - 1
                    && x.abs() <= half_width
                    && z.abs() <= half_width;
                let is_root = flare > 0 && x.abs().min(z.abs()) <= half_width / 3;
                if !is_core && !is_root {
                    continue;
                }
                let is_dark = bands.iter().any(|(band_y, thick, side)| {
                    (*band_y..band_y + thick).contains(&y) && x * side.x + z * side.z >= 0
                });
                out.push(TreeVoxel {
                    offset: base + IVec3::new(x, y, z),
                    voxel_type: if is_dark { VoxelType::BirchBark } else { VoxelType::BirchWood },
                });
            }
        }
    }
}

/// Un tallo completo (tronco, ramas y copa) de `height` voxels desde `foot`.
fn add_stem(foot: Vec3, height: f32, broad: bool, rng: &mut u32, clip: Clip, out: &mut Vec<TreeVoxel>) {
    let leaves = Foliage {
        body: VoxelType::BirchLeaves,
        shade: VoxelType::BirchLeavesDark,
        speck: VoxelType::BirchLeavesDark,
        speck_chance: 18,
    };
    let seed = next_rand(rng);
    let half_width = (height * 0.03).round().max(2.0) as i32;
    let crown_from = if broad { 0.44 } else { 0.46 };
    add_trunk(foot, height * 0.75, half_width, rng, out);

    // Cajas bajas alrededor del tronco, cada una sobre su rama.
    let low_boxes = if broad { 5 } else { 3 };
    let first_angle = rand01(rng) * TAU;
    for i in 0..low_boxes {
        let angle = first_angle + i as f32 * TAU / low_boxes as f32;
        let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
        let reach = height * if broad { 0.18 + 0.05 * rand01(rng) } else { 0.14 + 0.05 * rand01(rng) };
        let half = Vec3::new(1.0, 0.95, 1.0) * height * (0.065 + 0.035 * rand01(rng));
        let y = height * (crown_from - 0.01 + 0.16 * rand01(rng));
        let center = foot + dir * reach + Vec3::Y * y;
        let from = foot + Vec3::Y * (y - height * 0.22);
        let mut branch = Vec::new();
        let thickness = half_width as f32 * 0.5;
        voxelize_segment(Segment { start: from, end: center, thickness }, clip, &mut branch);
        for v in &mut branch {
            v.voxel_type = VoxelType::BirchWood;
        }
        out.append(&mut branch);
        add_box(center, half, leaves, seed, clip, out);
    }

    // Cuerpo de la copa: pila de cajas que se estrecha y se tuerce al subir.
    let stack = if broad { 3 } else { 5 };
    for i in 0..stack {
        let up = i as f32 / (stack - 1) as f32; // 0 abajo, 1 cima
        let half_y = height * if broad { 0.10 } else { 0.085 };
        let half = Vec3::new(0.0, half_y, 0.0)
            + Vec3::new(1.0, 0.0, 1.0) * height * (0.115 - 0.045 * up)
            + Vec3::new(rand01(rng), 0.0, rand01(rng)) * height * 0.025;
        let angle = rand01(rng) * TAU;
        let drift = Vec3::new(angle.cos(), 0.0, angle.sin()) * height * 0.055;
        let bottom = height * (crown_from + 0.12) + half_y;
        let y = bottom + (height - half_y - bottom) * up;
        add_box(foot + drift + Vec3::Y * y, half, leaves, seed, clip, out);
        // Bulto pegado a un lado: rompe la silueta de torre.
        let side = Vec3::new(-angle.sin(), 0.0, angle.cos()) * half.x;
        let bump = Vec3::splat(height * (0.045 + 0.025 * rand01(rng)));
        let bump_y = (y + half_y * 0.4).min(height - bump.y);
        add_box(foot + drift + side + Vec3::Y * bump_y, bump, leaves, seed, clip, out);
    }
}

/// Alcance horizontal de un abedul de `height` voxels.
pub fn birch_reach(height: i32) -> i32 {
    height * 2 / 5 + 2
}

/// Abedul de `height` voxels en total. `rng_seed` elige también la versión.
pub fn birch_template(rng_seed: u32, height: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut rng = rng_seed | 1;
    let shape = [Shape::Column, Shape::Broad, Shape::Twin][(next_rand(&mut rng) >> 8) as usize % 3];
    let h = height as f32;
    let mut out = Vec::new();
    if shape == Shape::Twin {
        let angle = rand01(&mut rng) * TAU;
        let apart = Vec3::new(angle.cos(), 0.0, angle.sin()) * h * 0.13;
        add_stem(-apart, h, false, &mut rng, clip, &mut out);
        let shorter = h * (0.60 + 0.15 * rand01(&mut rng));
        add_stem(apart, shorter, false, &mut rng, clip, &mut out);
    } else {
        add_stem(Vec3::ZERO, h, shape == Shape::Broad, &mut rng, clip, &mut out);
    }
    out
}

/// Arbusto frondoso: 4–6 cajas de follaje ATRAVESABLE, liso o con flores.
pub fn leafy_bush_template(rng_seed: u32, radius: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut rng = rng_seed | 1;
    let r = radius as f32;
    let (speck, speck_chance) = match (next_rand(&mut rng) >> 8) % 6 {
        0 => (VoxelType::RedFlower, 90),
        1 => (VoxelType::YellowFlower, 90),
        2 => (VoxelType::VioletFlower, 90),
        _ => (VoxelType::Bush, 60),
    };
    let foliage = Foliage { body: VoxelType::Fern, shade: VoxelType::Bush, speck, speck_chance };
    let seed = next_rand(&mut rng);

    let mut out = Vec::new();
    let half = Vec3::new(0.45, 0.55, 0.45) * r;
    add_box(Vec3::Y * half.y * 0.9, half, foliage, seed, clip, &mut out);
    let around = 3 + next_rand(&mut rng) % 3;
    let first_angle = rand01(&mut rng) * TAU;
    for i in 0..around {
        let angle = first_angle + i as f32 * TAU / around as f32;
        let half = Vec3::new(1.0, 0.9, 1.0) * r * (0.26 + 0.14 * rand01(&mut rng));
        let center = Vec3::new(angle.cos(), 0.0, angle.sin()) * (r - half.x) * 0.9
            + Vec3::Y * (half.y * 0.9 + r * 0.35 * rand01(&mut rng));
        add_box(center, half, foliage, seed, clip, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leafy_bushes_are_walk_through() {
        let bush = leafy_bush_template(7, 8, Clip::ALL);
        assert!(bush.iter().all(|v| !v.voxel_type.is_collidable()));
    }
}
