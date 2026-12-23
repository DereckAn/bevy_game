//! Abedul blanco del bioma helado: tronco pálido con una pequeña copa nevada.

use super::voxelize::{add_leaf_blob, voxelize_tapered, Clip, TreeVoxel};
use crate::voxel::VoxelType;
use bevy::prelude::*;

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
    fn white_birch_has_white_leaves_at_its_crown() {
        let voxels = white_birch_template(20, 3, Clip::ALL);
        assert!(voxels
            .iter()
            .any(|v| v.voxel_type == VoxelType::WhiteLeaves && v.offset.y >= 20));
    }
}
