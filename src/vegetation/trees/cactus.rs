//! Cactus (saguaro): una columna gruesa y redondeada con 1–3 brazos que salen en
//! horizontal y luego suben. Todo el cuerpo es `VoxelType::Cactus` (verde), sin
//! madera.

use super::voxelize::{add_leaf_blob, next_rand, voxelize_segment, Clip, Segment, TreeVoxel};
use crate::voxel::VoxelType;
use bevy::prelude::*;
use std::f32::consts::TAU;

/// Radio del cuerpo (voxels) para un cactus de `trunk_height`: ~0.5 m de
/// diámetro a 4 m de alto, ~0.7 m a 7 m.
pub fn cactus_radius(trunk_height: i32) -> f32 {
    1.5 + trunk_height as f32 * 0.03
}

/// Alcance horizontal máximo de los brazos (voxels), para `canopy_reach`.
pub fn cactus_reach(trunk_height: i32) -> i32 {
    let r = cactus_radius(trunk_height);
    (r + ARM_OUT_EXTRA_MAX + r * ARM_RADIUS).ceil() as i32 + 1
}

/// Radio de los brazos respecto al del cuerpo.
const ARM_RADIUS: f32 = 0.75;
/// Tramo horizontal del brazo más allá del cuerpo: 3..=6 voxels.
const ARM_OUT_EXTRA_MAX: f32 = 6.0;

/// Genera un cactus. `rng_seed` (del hash de la celda) → forma reproducible:
/// mismo `rng_seed` + `trunk_height` → mismos voxels.
pub fn cactus_template(rng_seed: u32, trunk_height: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut out = Vec::new();
    let mut rng = rng_seed | 1;
    let h = trunk_height as f32;
    let r = cactus_radius(trunk_height);
    let arm_r = r * ARM_RADIUS;

    // Cuerpo: columna redonda con la punta en cúpula.
    let top = Vec3::new(0.0, h - r, 0.0);
    let body = Segment { start: Vec3::ZERO, end: top, thickness: r };
    voxelize_segment(body, clip, &mut out);
    add_leaf_blob(top, r, VoxelType::Cactus, clip, &mut out);

    // Brazos repartidos alrededor del cuerpo, cada uno a su altura.
    let arms = 1 + next_rand(&mut rng) % 3; // 1..=3
    let first_angle = (next_rand(&mut rng) % 360) as f32 / 360.0 * TAU;
    for i in 0..arms {
        let angle = first_angle + i as f32 * TAU / arms as f32;
        let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
        let base_y = h * (0.3 + (next_rand(&mut rng) % 30) as f32 / 100.0); // 30–60 %
        let out_len = r + 3.0 + (next_rand(&mut rng) % 4) as f32; // hasta r + 6
        let elbow = Vec3::new(0.0, base_y, 0.0) + dir * out_len;
        // Sube hasta 15 % por debajo de la cima del cuerpo.
        let arm_top = Vec3::new(elbow.x, (h * 0.85 - arm_r).max(base_y + arm_r), elbow.z);
        let start = Vec3::new(0.0, base_y, 0.0);
        voxelize_segment(Segment { start, end: elbow, thickness: arm_r }, clip, &mut out);
        voxelize_segment(Segment { start: elbow, end: arm_top, thickness: arm_r }, clip, &mut out);
        add_leaf_blob(arm_top, arm_r, VoxelType::Cactus, clip, &mut out);
    }

    // `voxelize_segment` produce `Wood`; el cactus es verde de arriba abajo.
    for v in &mut out {
        v.voxel_type = VoxelType::Cactus;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cactus_is_all_cactus_voxels() {
        let v = cactus_template(1234, 50, Clip::ALL);
        assert!(v.iter().all(|t| t.voxel_type == VoxelType::Cactus));
    }

    #[test]
    fn cactus_body_is_about_half_a_metre_across_at_four_metres() {
        // 40 voxels de alto → radio 2.7 → 5 voxels de ancho, bajo los brazos.
        let width = cactus_template(7, 40, Clip::ALL)
            .iter()
            .filter(|t| t.offset.y == 5 && t.offset.z == 0)
            .map(|t| t.offset.x)
            .filter(|x| x.abs() <= 3)
            .count();
        assert_eq!(width, 5);
    }
}
