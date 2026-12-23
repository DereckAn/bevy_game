use crate::voxel::{VoxelType, VOXEL_TYPE_COUNT};
use bevy::prelude::*;

/// Conteo de voxels recolectados por el jugador, indexado por `VoxelType as usize`.
#[derive(Resource)]
pub struct Inventory(pub [u32; VOXEL_TYPE_COUNT]);

// A mano: `Default` solo se deriva para arrays de hasta 32 elementos.
impl Default for Inventory {
    fn default() -> Self {
        Self([0; VOXEL_TYPE_COUNT])
    }
}

impl Inventory {
    /// Suma `qty` voxels del tipo dado al inventario.
    pub fn add(&mut self, voxel_type: VoxelType, qty: u32) {
        self.0[voxel_type as usize] += qty;
    }
}

// Recurso de configuración insertado al arranque; los sistemas de cámara/movimiento
// aún no leen estos campos (pendiente de conectar el menú de ajustes).
#[allow(dead_code)]
#[derive(Resource, Default)]
pub struct GameSettings {
    pub mouse_sensitivity: f32,
    pub movement_speed: f32,
    pub fov: f32,
}

impl GameSettings {
    pub fn new() -> Self {
        Self {
            mouse_sensitivity: 0.002,
            movement_speed: 5.0,
            fov: 90.0,
        }
    }
}

/// Semilla del mundo actual.
///
/// Se aleatoriza en cada arranque para generar un mapa distinto cada vez.
#[derive(Resource, Clone, Copy)]
pub struct WorldSeed(pub i32);

impl WorldSeed {
    /// Genera una semilla aleatoria nueva.
    pub fn random() -> Self {
        Self(rand::random::<i32>())
    }

    /// Semilla fija del mapa de pruebas: el mismo mundo en cada partida, para
    /// que las capturas de Tracy sean comparables entre versiones.
    pub const TEST: Self = Self(1337);
}
/// Qué mundo/bioma se está generando.
///
/// Fijo al elegir en el menú; no cambia durante la partida. Hoy es global:
/// todo el mundo comparte un kind. Cuando lleguen los biomas en mosaico, el
/// valor vendrá de un `biome_at(x, z)` por columna en vez de este recurso,
/// pero las funciones de generación ya reciben `WorldKind` → sin reescritura.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WorldKind {
    /// Mundo por defecto: bosque templado (robles, abedules, arces, algún sauce).
    #[default]
    Normal,

    /// Desierto: arena, dunas, cactus.
    Desert,

    /// Helado: montañas altas nevadas, superficie nieve/hielo, árboles blancos.
    Ice,

    /// Manglar: costa plana a nivel del mar, lagunas y ríos de agua, fango/arena,
    /// mangles de raíces zancudas.
    Mangrove,

    /// Mapa de pruebas de rendimiento (semilla fija `WorldSeed::TEST`): relieve
    /// del helado, suelo del normal y TODAS las especies de árbol mezcladas,
    /// más densas. Pensado para cargar el juego al máximo de forma repetible.
    Test,
    /// Flat, vegetation-free central lane with scenery alongside it.
    Benchmark,
}
