// Constantes globales del juego

use bevy::math::Vec2;

// ============================================================================
// SISTEMA DE CHUNKS DINÁMICOS
// ============================================================================

// Chunk base de 32³ como "Lay of the Land"
pub const BASE_CHUNK_SIZE: usize = 32;

// Mapa FINITO: rectángulo centrado en el origen, X = ancho (5 km),
// Z = largo (15 km). Centrado para que el punto más lejano quede a 7.5 km y las
// posiciones f32 sigan precisas (~1 mm). Fuera no se genera nada.
pub const MAP_HALF_EXTENT_M: Vec2 = Vec2::new(2_500.0, 7_500.0);

// Tamaño de voxel en metros
pub const VOXEL_SIZE: f32 = 0.1;

// Nivel del mar (metros). En el bioma manglar, todo espacio de aire por debajo
// de esta altura se llena de agua durante la generación → lagunas y ríos.
pub const SEA_LEVEL_M: f32 = 1.0;


/// ¿Pertenece al mapa la columna cuyo CENTRO está en (x, z) metros? Chunks y
/// columnas del terreno lejano usan la misma regla, así sus bordes coinciden
/// (a media celda/chunk del límite exacto).
pub fn is_inside_map(center_xz: Vec2) -> bool {
    center_xz.cmpge(-MAP_HALF_EXTENT_M).all() && center_xz.cmplt(MAP_HALF_EXTENT_M).all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_reaches_7_5_km_along_z() {
        assert!(is_inside_map(Vec2::new(0.0, 7_499.0)) && is_inside_map(Vec2::new(0.0, -7_500.0)));
    }

    #[test]
    fn map_ends_2_5_km_along_x() {
        assert!(!is_inside_map(Vec2::new(2_500.0, 0.0)) && !is_inside_map(Vec2::new(-2_500.1, 0.0)));
    }
}
