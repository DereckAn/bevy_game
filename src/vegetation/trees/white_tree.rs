//! Árboles del bioma helado: un pino nevado (reutiliza la forma cónica del pino,
//! reetiquetando su madera/acículas a materiales blancos) y un abedul blanco
//! (tronco esbelto y pálido con una pequeña copa nevada).

use super::pine::pine_template;
use super::voxelize::{add_leaf_blob, voxelize_tapered, Clip, TreeVoxel};
use crate::voxel::VoxelType;
use bevy::prelude::*;

/// Pino nevado: misma silueta cónica que el pino normal, pero con corteza pálida
/// (`WhiteWood`) y acículas blancas (`WhiteLeaves`). Pura: reetiqueta la plantilla
/// del pino, así comparte su geometría reproducible.
pub fn snowy_pine_template(rng_seed: u32, trunk_height: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut voxels = pine_template(rng_seed, trunk_height, clip);
    for v in &mut voxels {
        v.voxel_type = match v.voxel_type {
            VoxelType::PineWood => VoxelType::WhiteWood,
            VoxelType::PineNeedles => VoxelType::WhiteLeaves,
            other => other,
        };
    }
    voxels
}

/// Abedul blanco: tronco redondo de `WhiteWood` que se afina, con una copa esférica
/// pequeña de `WhiteLeaves` en la cima. Pura: misma entrada → misma salida.
pub fn white_birch_template(trunk_height: i32, canopy_radius: i32, clip: Clip) -> Vec<TreeVoxel> {
    let mut voxels = Vec::new();

    // Tronco redondo que se afina: ~0.5 m de diámetro abajo, ~0.3 m arriba.
    let top = Vec3::new(0.0, trunk_height as f32, 0.0);
    voxelize_tapered(Vec3::ZERO, top, 2.5, 1.5, clip, &mut voxels);
    for v in &mut voxels {
        v.voxel_type = VoxelType::WhiteWood;
    }

    // Copa: esfera de WhiteLeaves sobre el tronco.
    add_leaf_blob(
        top,
        canopy_radius as f32,
        VoxelType::WhiteLeaves,
        clip,
        &mut voxels,
    );

    voxels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snowy_pine_uses_white_wood_near_the_top_of_its_trunk() {
        let voxels = snowy_pine_template(12345, 20, Clip::ALL);
        assert!(voxels
            .iter()
            .any(|v| v.voxel_type == VoxelType::WhiteWood && v.offset.y >= 18));
    }

    #[test]
    fn white_birch_has_white_leaves_at_its_crown() {
        let voxels = white_birch_template(20, 3, Clip::ALL);
        assert!(voxels
            .iter()
            .any(|v| v.voxel_type == VoxelType::WhiteLeaves && v.offset.y >= 20));
    }
}
