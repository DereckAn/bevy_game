//! Relleno del suelo entre árboles: rocas, madera muerta, helechos y cactus
//! barril. Usan la misma colocación por celdas que los árboles, así que también
//! salen enteros a través de los bordes de chunk.

use super::organic::{dead_spec, organic_template};
use super::voxelize::{
    add_leaf_blob, rand01, voxelize_segment, voxelize_tapered, Clip, Segment, TreeVoxel,
};
use crate::voxel::VoxelType;
use bevy::prelude::*;
use std::f32::consts::{PI, TAU};

fn paint(voxels: &mut [TreeVoxel], voxel_type: VoxelType) {
    for v in voxels {
        v.voxel_type = voxel_type;
    }
}

/// Roca: esfera cortada por planos al azar, que le dan caras. Va medio
/// enterrada para que no flote en las cuestas.
pub fn boulder_template(rng_seed: u32, radius: i32) -> Vec<TreeVoxel> {
    let mut rng = rng_seed | 1;
    let r = radius as f32;
    let cuts: [(Vec3, f32); 6] = std::array::from_fn(|_| {
        let angle = rand01(&mut rng) * TAU;
        let normal = Vec3::new(angle.cos(), rand01(&mut rng), angle.sin()).normalize();
        (normal, r * (0.55 + 0.35 * rand01(&mut rng)))
    });
    let center_y = radius / 4;

    let mut voxels = Vec::new();
    for x in -radius..=radius {
        for y in -radius..=radius {
            for z in -radius..=radius {
                let p = Vec3::new(x as f32, y as f32, z as f32);
                if p.length_squared() <= r * r && cuts.iter().all(|(n, d)| p.dot(*n) <= *d) {
                    voxels.push(TreeVoxel {
                        offset: IVec3::new(x, y + center_y, z),
                        voxel_type: VoxelType::Stone,
                    });
                }
            }
        }
    }
    voxels
}

/// Grupo de tres agujas inclinadas (roca del desierto o picos de hielo): una
/// principal de `height` voxels y dos menores a su lado.
pub fn spire_template(rng_seed: u32, height: i32, voxel_type: VoxelType, clip: Clip) -> Vec<TreeVoxel> {
    let mut rng = rng_seed | 1;
    let h = height as f32;
    let base = if voxel_type == VoxelType::Ice { 1.5 + h * 0.07 } else { 3.0 + h * 0.08 };
    let first_angle = rand01(&mut rng) * TAU;

    let mut voxels = Vec::new();
    for i in 0..3 {
        let angle = first_angle + i as f32 * TAU / 3.0;
        let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
        let (offset, size) = if i == 0 { (0.0, 1.0) } else { (base * 1.3, 0.4 + 0.3 * rand01(&mut rng)) };
        let foot = dir * offset;
        let tip = foot + dir * (h * size * 0.12) + Vec3::Y * (h * size);
        // Arranca bajo tierra: en una cuesta la base no queda en el aire.
        voxelize_tapered(foot - Vec3::Y * base, tip, base * size.max(0.6), 0.7, clip, &mut voxels);
    }
    paint(&mut voxels, voxel_type);
    voxels
}

/// Tronco caído de `length` voxels, tumbado en un ángulo al azar.
pub fn log_template(rng_seed: u32, length: i32, radius: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut rng = rng_seed | 1;
    let angle = rand01(&mut rng) * TAU;
    let half = Vec3::new(angle.cos(), 0.0, angle.sin()) * (length as f32 * 0.5);
    let center = Vec3::Y * (radius - 1) as f32;
    let mut voxels = Vec::new();
    let log = Segment { start: center - half, end: center + half, thickness: radius as f32 };
    voxelize_segment(log, clip, &mut voxels);
    voxels
}

/// Tocón: cilindro de tapa plana, un voxel más ancho a ras de suelo.
pub fn stump_template(height: i32, radius: i32) -> Vec<TreeVoxel> {
    let mut voxels = Vec::new();
    // Baja un poco bajo tierra para no flotar en las cuestas.
    for y in -3..=height {
        let r = if y <= 1 { radius + 1 } else { radius };
        for x in -r..=r {
            for z in -r..=r {
                if x * x + z * z <= r * r {
                    voxels.push(TreeVoxel {
                        offset: IVec3::new(x, y, z),
                        voxel_type: VoxelType::Wood,
                    });
                }
            }
        }
    }
    voxels
}

/// Árbol muerto de `height` voxels, con la madera del bioma.
pub fn dead_tree_template(rng_seed: u32, height: i32, wood: VoxelType, clip: Clip) -> Vec<TreeVoxel> {
    let mut voxels = organic_template(&dead_spec(), rng_seed, height, clip);
    if wood != VoxelType::Wood {
        paint(&mut voxels, wood); // sin surcos: el helado no tiene madera oscura
    }
    voxels
}

/// Helecho: frondas que salen del centro, suben y se arquean hacia fuera.
pub fn fern_template(rng_seed: u32, radius: i32) -> Vec<TreeVoxel> {
    const FRONDS: usize = 7;
    let mut rng = rng_seed | 1;
    let r = radius as f32;
    let first_angle = rand01(&mut rng) * TAU;
    let mut voxels = Vec::new();
    for i in 0..FRONDS {
        let angle = first_angle + i as f32 * TAU / FRONDS as f32;
        for step in 0..=radius * 2 {
            let t = step as f32 / (radius * 2) as f32;
            let y = r * 0.8 * (t * PI * 0.8).sin();
            let p = Vec3::new(angle.cos() * r * t, y, angle.sin() * r * t);
            voxels.push(TreeVoxel {
                offset: p.round().as_ivec3(),
                voxel_type: VoxelType::Fern,
            });
        }
    }
    voxels
}

/// Cactus barril: una bola apoyada en el suelo.
pub fn barrel_cactus_template(radius: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut voxels = Vec::new();
    let center = Vec3::Y * (radius - 1) as f32;
    add_leaf_blob(center, radius as f32, VoxelType::Cactus, clip, &mut voxels);
    voxels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dead_tree_has_no_leaves() {
        let voxels = dead_tree_template(777, 40, VoxelType::WhiteWood, Clip::ALL);
        assert!(voxels.iter().all(|v| v.voxel_type == VoxelType::WhiteWood));
    }

    #[test]
    fn boulders_reach_below_ground() {
        assert!(boulder_template(5, 10).iter().any(|v| v.offset.y <= -5));
    }
}
