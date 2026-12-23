//! Pino nevado del bioma helado: tronco recto que se afina + verticilos de ramas cortas que se acortan
//! hacia la cima (silueta cónica), con mechones de hojas en las puntas.

use super::voxelize::{
    add_leaf_blob, next_rand, voxelize_segment, voxelize_tapered, Clip, Segment, TreeVoxel,
};
use crate::voxel::VoxelType;
use bevy::prelude::*;
use std::f32::consts::{PI, TAU};

/// Genera un PINO. `rng_seed` (del hash de la celda) hace que cada pino varíe
/// pero sea reproducible. Pura: mismo `rng_seed` + `trunk_height` → mismos voxels.
pub fn pine_template(rng_seed: u32, trunk_height: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut voxels: Vec<TreeVoxel> = Vec::new();
    let mut leaf_centers: Vec<(Vec3, f32)> = Vec::new();
    let mut rng = rng_seed | 1; // evitar estado 0 (xorshift se queda atascado en 0)

    let h = trunk_height as f32;
    // Las proporciones se diseñaron para ~50 voxels; los pinos altos escalan
    // ramas, verticilos y mechones con su altura.
    let s = pine_scale(trunk_height);
    let base_thickness = 2.5 + h * 0.03; // grueso en la base
    let tip_thickness = 0.6 * s; // fino en la cima

    // 1. Tronco recto que se afina hacia arriba (voxeles de Wood).
    voxelize_tapered(
        Vec3::ZERO,
        Vec3::new(0.0, h, 0.0),
        base_thickness,
        tip_thickness,
        clip,
        &mut voxels,
    );

    // 2. Verticilos de ramas: cada ~3 voxels desde el 35% de la altura a la cima.
    let lowest = (h * 0.35) as i32;
    let top = trunk_height - 1;
    let step = (3.0 * s).round() as usize;
    for y in (lowest..=top).step_by(step) {
        let up = (y - lowest) as f32 / (top - lowest).max(1) as f32; // 0 abajo, 1 cima
        let branch_len = (1.0 + 4.5 * (1.0 - up)) * s; // largas abajo, cortas arriba → cono
        let count = 3 + (next_rand(&mut rng) % 2) as i32; // 3 o 4 ramas por verticilo
        let base_angle = (next_rand(&mut rng) % 360) as f32 * PI / 180.0;
        for b in 0..count {
            let angle = base_angle + b as f32 * (TAU / count as f32);
            let dir = Vec3::new(angle.cos(), -0.3, angle.sin()).normalize();
            let start = Vec3::new(0.0, y as f32, 0.0);
            let end = start + dir * branch_len;
            voxelize_segment(
                Segment {
                    start,
                    end,
                    thickness: 0.5 * s,
                },
                clip,
                &mut voxels,
            );
            leaf_centers.push((end, (1.3 + (1.0 - up) * 1.0) * s)); // copa más ancha abajo
        }
    }

    // 3. Mechón en la punta.
    leaf_centers.push((Vec3::new(0.0, h, 0.0), 1.6 * s));

    // 4. Hojas DESPUÉS de la madera. Al estampar (solo sobre aire), la madera gana
    //    los solapes (tronco/ramas visibles) y las hojas rellenan alrededor.
    for (center, radius) in leaf_centers {
        let first = voxels.len();
        add_leaf_blob(center, radius, VoxelType::PineNeedles, clip, &mut voxels);
        // Nieve posada en la parte alta de cada mechón.
        let snow_line = center.y + radius * 0.35;
        for v in &mut voxels[first..] {
            if v.offset.y as f32 > snow_line {
                v.voxel_type = VoxelType::Snow;
            }
        }
    }

    // El tronco/ramas se rasterizan como `Wood` (helper compartido con el roble);
    // reetiquétalos a `PineWood` para que tomen su propia paleta al pintar.
    for v in &mut voxels {
        if v.voxel_type == VoxelType::Wood {
            v.voxel_type = VoxelType::PineWood;
        }
    }

    voxels
}

/// Escala de ramas y mechones respecto al pino de ~50 voxels (nunca menor).
pub fn pine_scale(trunk_height: i32) -> f32 {
    (trunk_height as f32 / 50.0).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::VoxelType;

    #[test]
    fn pine_has_wood_near_the_top_of_its_trunk() {
        let voxels = pine_template(12345, 20, Clip::ALL);
        assert!(voxels
            .iter()
            .any(|v| v.voxel_type == VoxelType::PineWood && v.offset.y >= 18));
    }
}
