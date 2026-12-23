//! Configuración de vegetación — el único lugar para ajustar colores y activar/
//! desactivar tipos de vegetación. Son constantes: **edita y recompila** para
//! aplicar los cambios.
//!
//! Colores en sRGB como `[r, g, b]` con cada canal en 0.0..=1.0.

// ============================================================================
// ACTIVAR / DESACTIVAR (por tipo)
// ============================================================================

/// Árboles grandes y pequeños (pinos, robles, arbustitos tipo árbol).
pub const ENABLE_TREES: bool = true;

/// Arbustos (montículos de follaje atravesable).
pub const ENABLE_BUSHES: bool = true;

/// Tufos de pasto (follaje atravesable sobre el suelo).
pub const ENABLE_GRASS: bool = true;

// ============================================================================
// COLORES (sRGB, 0.0..=1.0)
// ============================================================================

/// Tronco y ramas de roble (madera). Color base #733805; el pintado genera una
/// paleta tonal (más oscuro↔más claro) a partir de él, ver [`DARK_MUL`]/[`LIGHT_MUL`].
pub const WOOD_COLOR: [f32; 3] = [0.451, 0.220, 0.020];

// Tronco y ramas de pino: marrón rojizo.
pub const PINE_WOOD_COLOR: [f32; 3] = [0.48, 0.29, 0.17];

/// Copas de los robles (hojas genéricas).
pub const LEAVES_COLOR: [f32; 3] = [0.27, 0.57, 0.17];
pub const OAK_LEAVES_LIGHT_COLOR: [f32; 3] = [0.43, 0.72, 0.23];
pub const OAK_LEAVES_DARK_COLOR: [f32; 3] = [0.13, 0.38, 0.13];

/// Acículas de los pinos (verde oscuro).
pub const PINE_COLOR: [f32; 3] = [0.08, 0.30, 0.12];

/// Abedul: tronco blanco, bandas de corteza, copa verde claro y su base en sombra.
pub const BIRCH_WOOD_COLOR: [f32; 3] = [0.90, 0.88, 0.85];
pub const BIRCH_BARK_COLOR: [f32; 3] = [0.24, 0.20, 0.18];
pub const BIRCH_LEAVES_COLOR: [f32; 3] = [0.46, 0.76, 0.28];
pub const BIRCH_LEAVES_DARK_COLOR: [f32; 3] = [0.18, 0.52, 0.18];

/// Sauce: verde vivo arriba, verde azulado en las puntas que cuelgan.
pub const WILLOW_LEAVES_COLOR: [f32; 3] = [0.54, 0.77, 0.16];
pub const WILLOW_LEAVES_MID_COLOR: [f32; 3] = [0.29, 0.60, 0.24];
pub const WILLOW_LEAVES_DEEP_COLOR: [f32; 3] = [0.13, 0.47, 0.35];

/// Arce en otoño.
pub const MAPLE_LEAVES_ORANGE_COLOR: [f32; 3] = [0.88, 0.43, 0.11];
pub const MAPLE_LEAVES_RED_COLOR: [f32; 3] = [0.71, 0.18, 0.11];
pub const MAPLE_LEAVES_GOLD_COLOR: [f32; 3] = [0.93, 0.66, 0.16];
pub const MAPLE_LEAVES_DARK_COLOR: [f32; 3] = [0.46, 0.10, 0.09];

pub const BIRCH_LEAVES_LIGHT_COLOR: [f32; 3] = [0.64, 0.84, 0.36];

/// Surcos de la corteza.
pub const DARK_WOOD_COLOR: [f32; 3] = [0.26, 0.13, 0.05];

/// Árbol viejo: verde oliva a la luz, verde bosque en sombra.
pub const ANCIENT_LEAVES_LIGHT_COLOR: [f32; 3] = [0.57, 0.75, 0.15];
pub const ANCIENT_LEAVES_COLOR: [f32; 3] = [0.32, 0.55, 0.13];
pub const ANCIENT_LEAVES_DARK_COLOR: [f32; 3] = [0.11, 0.35, 0.15];
pub const HANGING_MOSS_COLOR: [f32; 3] = [0.55, 0.65, 0.28];

pub const BUSH_LIGHT_COLOR: [f32; 3] = [0.40, 0.64, 0.24];

/// Tufos de pasto.
pub const GRASS_COLOR: [f32; 3] = [0.20, 0.55, 0.15];

/// Tufos de pasto seco del desierto (#E49E49).
pub const DESERT_GRASS_COLOR: [f32; 3] = [0.894, 0.620, 0.286];

/// Arbustos (verde más oscuro para distinguirlos del pasto).
pub const BUSH_COLOR: [f32; 3] = [0.10, 0.32, 0.10];

/// Arbustos secos del desierto (#9C5906).
pub const DESERT_BUSH_COLOR: [f32; 3] = [0.612, 0.349, 0.024];

/// Cactus (verde saguaro, algo azulado/apagado).
pub const CACTUS_COLOR: [f32; 3] = [0.24, 0.45, 0.26];

// Paleta pizarra-azulada del bioma helado (de claro a oscuro):
// #d5dbe2 nieve · #b3bfcb hielo · #778ca4 copas · #4f6271 troncos · (#313c45 libre)

/// Nieve de superficie: el tono más claro de la paleta (#d5dbe2).
pub const SNOW_COLOR: [f32; 3] = [0.835, 0.859, 0.886];

/// Hielo bajo la nieve: gris-azul claro, algo más oscuro que la nieve (#b3bfcb).
pub const ICE_COLOR: [f32; 3] = [0.702, 0.749, 0.796];

/// Tronco/ramas de los árboles del bioma helado: pizarra oscura, contrasta
/// contra la nieve (#4f6271).
pub const WHITE_WOOD_COLOR: [f32; 3] = [0.310, 0.384, 0.443];

/// Copas de los árboles del bioma helado: pizarra media azulada (#778ca4).
pub const WHITE_LEAVES_COLOR: [f32; 3] = [0.467, 0.549, 0.643];

// Paleta del bioma manglar (tomada de las fotos: turquesa costero, fango marrón,
// mangles de tronco gris-marrón y copa verde vivo).

/// Agua costera turquesa. Es el color del material translúcido del agua (el
/// alpha lo pone el material, no esta constante).
pub const WATER_COLOR: [f32; 3] = [0.157, 0.549, 0.580];

/// Fango de la llanura de marea: marrón oscuro húmedo.
pub const MUD_COLOR: [f32; 3] = [0.282, 0.235, 0.157];

/// Tronco y raíces zancudas del mangle: marrón grisáceo.
pub const MANGROVE_WOOD_COLOR: [f32; 3] = [0.337, 0.271, 0.204];

/// Copa del mangle: verde vivo.
pub const MANGROVE_LEAVES_COLOR: [f32; 3] = [0.235, 0.522, 0.196];

// Relleno del suelo entre árboles.

/// Helechos: verde fresco, más claro que los arbustos.
pub const FERN_COLOR: [f32; 3] = [0.22, 0.48, 0.14];

/// Flores rojas (amapolas).
pub const RED_FLOWER_COLOR: [f32; 3] = [0.82, 0.14, 0.12];

/// Flores amarillas.
pub const YELLOW_FLOWER_COLOR: [f32; 3] = [0.95, 0.78, 0.15];

/// Flores violetas.
pub const VIOLET_FLOWER_COLOR: [f32; 3] = [0.52, 0.30, 0.78];

/// Arbustos nevados: entre la nieve y las copas heladas.
pub const SNOW_BUSH_COLOR: [f32; 3] = [0.640, 0.710, 0.780];
