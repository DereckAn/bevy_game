//! Sistema de tipos de voxels
//!
//! Define los diferentes materiales que pueden existir en el mundo,
//! sus propiedades físicas, y cómo se comportan.

use crate::core::WorldKind;
use crate::vegetation::config;
use bevy::prelude::*;

/// Helper: convierte un color de config `[r,g,b]` (sRGB) en `Color`.
#[inline]
fn rgb(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

// ============================================================================
// VOXEL TYPE ENUM
// ============================================================================

/// Número de variantes de `VoxelType` (Air=0 .. OakLeavesDark=47). Dimensiona tablas
/// indexadas por `VoxelType as usize` (materiales de drops, inventario). Máximo
/// 64: el greedy mesher guarda los materiales de cada capa en los bits de un `u64`.
pub const VOXEL_TYPE_COUNT: usize = 48;

/// Tipo de voxel que representa diferentes materiales del mundo.
///
/// Cada tipo tiene propiedades únicas como dureza, color, y drops.
///
/// # Diseño
/// - `Copy + Clone`: Para copiar rápidamente sin allocaciones
/// - `PartialEq + Eq`: Para comparar tipos
/// - `Default`: Air es el valor por defecto
/// - `u8` repr: Optimización de memoria (1 byte por voxel en lugar de 8+)
#[derive(Copy, Clone, PartialEq, Eq, Default, Debug)]
#[repr(u8)] // Usa solo 1 byte en memoria
pub enum VoxelType {
    /// Aire - espacio vacío
    #[default]
    Air = 0,

    /// Tierra - material común, fácil de excavar
    Dirt = 1,

    /// Piedra - material duro, requiere pico
    Stone = 2,

    /// Madera - de árboles, requiere hacha
    Wood = 3,

    /// Metal - muy duro, requiere pico avanzado
    Metal = 4,

    /// Pasto - tierra con vegetación
    Grass = 5,

    /// Arena - material suave del desierto
    Sand = 6,

    /// Hojas -  Follajes de los arboles
    Leaves = 7,

    /// Follaje atravesable (pasto): se ve pero NO colisiona.
    Foliage = 8,

    /// Arbusto atravesable: como el follaje pero verde más oscuro (se distingue).
    Bush = 9,

    /// Acículas de pino: como las hojas, pero color propio (verde oscuro).
    PineNeedles = 10,

    /// Hojas de abedul: como las hojas, pero verde claro.
    BirchLeaves = 11,

    /// Madera de pino: como `Wood`, pero con su propia paleta tonal (más oscura).
    PineWood = 12,

    /// Cactus: cuerpo carnoso del desierto (verde), sólido y colisionable.
    Cactus = 13,

    /// Pasto seco del desierto: follaje atravesable, color arena (#E49E49).
    DesertGrass = 14,

    /// Arbusto seco del desierto: follaje atravesable, color marrón (#9C5906).
    DesertBush = 15,

    /// Nieve: superficie del bioma helado, suave, casi blanca.
    Snow = 16,

    /// Hielo: capa bajo la nieve, más dura, blanco azulado.
    Ice = 17,

    /// Madera pálida: tronco de los árboles del bioma helado.
    WhiteWood = 18,

    /// Hojas blancas: copa nevada de los árboles del bioma helado.
    WhiteLeaves = 19,

    /// Agua: se ve translúcida y NO colisiona (el jugador entra y nada).
    /// Se renderiza en su propia malla/material, no por la paleta tonal.
    Water = 20,

    /// Fango: superficie del manglar, marrón oscuro húmedo.
    Mud = 21,

    /// Madera de mangle: tronco y raíces zancudas, marrón grisáceo.
    MangroveWood = 22,

    /// Hojas de mangle: copa densa verde vivo.
    MangroveLeaves = 23,

    /// Helecho: planta atravesable, verde fresco.
    Fern = 24,

    /// Flor roja (amapola), atravesable.
    RedFlower = 25,

    /// Flor amarilla, atravesable.
    YellowFlower = 26,

    /// Flor violeta, atravesable.
    VioletFlower = 27,

    /// Arbusto nevado del bioma helado, atravesable.
    SnowBush = 28,

    /// Madera de abedul: tronco blanco.
    BirchWood = 29,

    /// Corteza oscura de abedul: las bandas del tronco.
    BirchBark = 30,

    /// Hojas de abedul en sombra: la base de las copas.
    BirchLeavesDark = 31,

    /// Hojas de sauce, techo de la copa. Atravesables, como toda la cortina.
    WillowLeaves = 32,

    /// Hojas de sauce a media cortina.
    WillowLeavesMid = 33,

    /// Hojas de sauce en las puntas que cuelgan.
    WillowLeavesDeep = 34,

    /// Hojas de arce naranjas.
    MapleLeavesOrange = 35,

    /// Hojas de arce rojas.
    MapleLeavesRed = 36,

    /// Hojas de arce doradas.
    MapleLeavesGold = 37,

    /// Hojas de abedul a la luz.
    BirchLeavesLight = 38,

    /// Hojas de arce en sombra.
    MapleLeavesDark = 39,

    /// Surcos de la corteza de los troncos marrones.
    DarkWood = 40,

    /// Hojas del árbol viejo a la luz.
    AncientLeavesLight = 41,

    /// Hojas del árbol viejo.
    AncientLeaves = 42,

    /// Hojas del árbol viejo en sombra.
    AncientLeavesDark = 43,

    /// Musgo que cuelga de las ramas, atravesable.
    HangingMoss = 44,

    /// Hojas de arbusto a la luz, atravesables.
    BushLight = 45,

    /// Hojas de roble a la luz.
    OakLeavesLight = 46,

    /// Hojas de roble en sombra.
    OakLeavesDark = 47,
}

// ============================================================================
// VOXEL PROPERTIES
// ============================================================================

/// Propiedades físicas y de gameplay de un tipo de voxel.
///
/// # Campos
/// - `hardness`: Resistencia a destrucción (0.0 = instantáneo, 10.0 = muy duro)
/// - `color`: Color base para rendering
/// - `is_solid`: Si tiene colisión física
/// - `drops_self`: Si dropea el mismo material al destruirse
#[derive(Clone, Debug)]
pub struct VoxelProperties {
    /// Dureza del material (0.0 = muy suave, 10.0 = muy duro)
    ///
    /// Esto afecta:
    /// - Tiempo para destruir
    /// - Qué herramienta se necesita
    /// - Cantidad de drops
    pub hardness: f32,

    /// Color base del voxel (usado para rendering)
    pub color: Color,

    /// Si el voxel es sólido (tiene colisión)
    // Los siguientes campos son parte del modelo de material para el sistema de
    // colisión/drops/UI, aún no consumidos por completo.
    #[allow(dead_code)]
    pub is_solid: bool,

    /// Si dropea el mismo material al destruirse
    #[allow(dead_code)]
    pub drops_self: bool,

    /// Nombre legible del material
    #[allow(dead_code)]
    pub name: &'static str,

    /// Densidad del voxel
    pub density: f32,
}

// ============================================================================
// IMPLEMENTACIÓN
// ============================================================================

impl VoxelType {
    /// Obtiene las propiedades de este tipo de voxel.
    ///
    /// # Ejemplo
    /// ```ignore
    /// let stone = VoxelType::Stone;
    /// let props = stone.properties();
    /// println!("Hardness: {}", props.hardness); // 5.0
    /// ```
    pub fn properties(&self) -> VoxelProperties {
        match self {
            VoxelType::Air => VoxelProperties {
                hardness: 0.0,
                color: Color::srgba(0.0, 0.0, 0.0, 0.0), // Transparente
                is_solid: false,
                drops_self: false,
                name: "Air",
                density: 0.0,
            },

            VoxelType::Dirt => VoxelProperties {
                hardness: 1.0,                       // Fácil de excavar
                color: Color::srgb(0.55, 0.35, 0.2), // Marrón tierra
                is_solid: true,
                drops_self: true,
                name: "Dirt",
                density: 1.0,
            },

            VoxelType::Stone => VoxelProperties {
                hardness: 5.0,                     // Requiere pico
                color: Color::srgb(0.5, 0.5, 0.5), // Gris
                is_solid: true,
                drops_self: true,
                name: "Stone",
                density: 2.5,
            },

            VoxelType::Wood => VoxelProperties {
                hardness: 2.0, // Requiere hacha (más eficiente)
                color: rgb(config::WOOD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "Wood",
                density: 1.5,
            },

            VoxelType::Metal => VoxelProperties {
                hardness: 10.0,                    // Muy duro, requiere pico avanzado
                color: Color::srgb(0.7, 0.7, 0.8), // Gris metálico
                is_solid: true,
                drops_self: true,
                name: "Metal",
                density: 4.0,
            },

            VoxelType::Grass => VoxelProperties {
                hardness: 1.0,                     // Igual que tierra
                color: Color::srgb(0.3, 0.6, 0.2), // Verde pasto
                is_solid: true,
                drops_self: false, // Dropea tierra en su lugar
                name: "Grass",
                density: 0.5,
            },

            VoxelType::Sand => VoxelProperties {
                hardness: 0.5,                      // Muy fácil de excavar
                color: Color::srgb(0.9, 0.85, 0.6), // Amarillo arena
                is_solid: true,
                drops_self: true,
                name: "Sand",
                density: 1.0,
            },

            VoxelType::Leaves => VoxelProperties {
                hardness: 0.2, // Muy suave
                color: rgb(config::LEAVES_COLOR),
                is_solid: true,   // Tiene colisión
                drops_self: true, // Dropea nada o sticks
                name: "Leaves",
                density: 0.1,
            },

            VoxelType::Foliage => VoxelProperties {
                hardness: 0.1, // se rompe al instante
                color: rgb(config::GRASS_COLOR),
                is_solid: true, // ocupa la celda (se renderiza)
                drops_self: false,
                name: "Foliage",
                density: 0.1,
            },

            VoxelType::Bush => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::BUSH_COLOR),
                is_solid: true, // se renderiza
                drops_self: false,
                name: "Bush",
                density: 0.1,
            },

            VoxelType::PineNeedles => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::PINE_COLOR),
                is_solid: true,
                drops_self: true,
                name: "PineNeedles",
                density: 0.1,
            },

            VoxelType::BirchLeaves => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::BIRCH_LEAVES_COLOR),
                is_solid: true,
                drops_self: true,
                name: "BirchLeaves",
                density: 0.1,
            },

            VoxelType::PineWood => VoxelProperties {
                hardness: 2.0,
                color: rgb(config::PINE_WOOD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "PineWood",
                density: 1.5,
            },

            VoxelType::Cactus => VoxelProperties {
                hardness: 0.4,
                color: rgb(config::CACTUS_COLOR),
                is_solid: true,
                drops_self: true,
                name: "Cactus",
                density: 0.3,
            },

            VoxelType::DesertGrass => VoxelProperties {
                hardness: 0.1, // se rompe al instante, como el follaje
                color: rgb(config::DESERT_GRASS_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "DesertGrass",
                density: 0.1,
            },

            VoxelType::DesertBush => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::DESERT_BUSH_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "DesertBush",
                density: 0.1,
            },

            VoxelType::Snow => VoxelProperties {
                hardness: 0.5, // suave, como la arena
                color: rgb(config::SNOW_COLOR),
                is_solid: true,
                drops_self: true,
                name: "Snow",
                density: 0.7,
            },

            VoxelType::Ice => VoxelProperties {
                hardness: 3.0, // más duro que la nieve, requiere pico
                color: rgb(config::ICE_COLOR),
                is_solid: true,
                drops_self: true,
                name: "Ice",
                density: 2.0,
            },

            VoxelType::WhiteWood => VoxelProperties {
                hardness: 2.0,
                color: rgb(config::WHITE_WOOD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "WhiteWood",
                density: 1.5,
            },

            VoxelType::WhiteLeaves => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::WHITE_LEAVES_COLOR),
                is_solid: true,
                drops_self: true,
                name: "WhiteLeaves",
                density: 0.1,
            },

            VoxelType::Water => VoxelProperties {
                hardness: 0.0,
                color: rgb(config::WATER_COLOR),
                is_solid: true, // se renderiza, pero NO colisiona (ver is_collidable)
                drops_self: false,
                name: "Water",
                density: 0.0,
            },

            VoxelType::Mud => VoxelProperties {
                hardness: 0.6,
                color: rgb(config::MUD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "Mud",
                density: 1.0,
            },

            VoxelType::MangroveWood => VoxelProperties {
                hardness: 2.0,
                color: rgb(config::MANGROVE_WOOD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "MangroveWood",
                density: 1.5,
            },

            VoxelType::MangroveLeaves => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::MANGROVE_LEAVES_COLOR),
                is_solid: true,
                drops_self: true,
                name: "MangroveLeaves",
                density: 0.1,
            },

            VoxelType::Fern => VoxelProperties {
                hardness: 0.1,
                color: rgb(config::FERN_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "Fern",
                density: 0.1,
            },

            VoxelType::RedFlower => VoxelProperties {
                hardness: 0.1,
                color: rgb(config::RED_FLOWER_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "RedFlower",
                density: 0.1,
            },

            VoxelType::YellowFlower => VoxelProperties {
                hardness: 0.1,
                color: rgb(config::YELLOW_FLOWER_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "YellowFlower",
                density: 0.1,
            },

            VoxelType::VioletFlower => VoxelProperties {
                hardness: 0.1,
                color: rgb(config::VIOLET_FLOWER_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "VioletFlower",
                density: 0.1,
            },

            VoxelType::SnowBush => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::SNOW_BUSH_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "SnowBush",
                density: 0.1,
            },

            VoxelType::BirchWood => VoxelProperties {
                hardness: 2.0,
                color: rgb(config::BIRCH_WOOD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "BirchWood",
                density: 1.5,
            },

            VoxelType::BirchBark => VoxelProperties {
                hardness: 2.0,
                color: rgb(config::BIRCH_BARK_COLOR),
                is_solid: true,
                drops_self: true,
                name: "BirchBark",
                density: 1.5,
            },

            VoxelType::BirchLeavesDark => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::BIRCH_LEAVES_DARK_COLOR),
                is_solid: true,
                drops_self: true,
                name: "BirchLeavesDark",
                density: 0.1,
            },

            VoxelType::WillowLeaves => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::WILLOW_LEAVES_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: true,
                name: "WillowLeaves",
                density: 0.1,
            },

            VoxelType::WillowLeavesMid => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::WILLOW_LEAVES_MID_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: true,
                name: "WillowLeavesMid",
                density: 0.1,
            },

            VoxelType::WillowLeavesDeep => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::WILLOW_LEAVES_DEEP_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: true,
                name: "WillowLeavesDeep",
                density: 0.1,
            },

            VoxelType::MapleLeavesOrange => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::MAPLE_LEAVES_ORANGE_COLOR),
                is_solid: true,
                drops_self: true,
                name: "MapleLeavesOrange",
                density: 0.1,
            },

            VoxelType::MapleLeavesRed => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::MAPLE_LEAVES_RED_COLOR),
                is_solid: true,
                drops_self: true,
                name: "MapleLeavesRed",
                density: 0.1,
            },

            VoxelType::MapleLeavesGold => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::MAPLE_LEAVES_GOLD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "MapleLeavesGold",
                density: 0.1,
            },

            VoxelType::BirchLeavesLight => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::BIRCH_LEAVES_LIGHT_COLOR),
                is_solid: true,
                drops_self: true,
                name: "BirchLeavesLight",
                density: 0.1,
            },

            VoxelType::MapleLeavesDark => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::MAPLE_LEAVES_DARK_COLOR),
                is_solid: true,
                drops_self: true,
                name: "MapleLeavesDark",
                density: 0.1,
            },

            VoxelType::DarkWood => VoxelProperties {
                hardness: 2.0,
                color: rgb(config::DARK_WOOD_COLOR),
                is_solid: true,
                drops_self: true,
                name: "DarkWood",
                density: 1.5,
            },

            VoxelType::AncientLeavesLight => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::ANCIENT_LEAVES_LIGHT_COLOR),
                is_solid: true,
                drops_self: true,
                name: "AncientLeavesLight",
                density: 0.1,
            },

            VoxelType::AncientLeaves => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::ANCIENT_LEAVES_COLOR),
                is_solid: true,
                drops_self: true,
                name: "AncientLeaves",
                density: 0.1,
            },

            VoxelType::AncientLeavesDark => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::ANCIENT_LEAVES_DARK_COLOR),
                is_solid: true,
                drops_self: true,
                name: "AncientLeavesDark",
                density: 0.1,
            },

            VoxelType::HangingMoss => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::HANGING_MOSS_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "HangingMoss",
                density: 0.1,
            },

            VoxelType::BushLight => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::BUSH_LIGHT_COLOR),
                is_solid: true, // se renderiza, pero no colisiona (ver is_collidable)
                drops_self: false,
                name: "BushLight",
                density: 0.1,
            },

            VoxelType::OakLeavesLight => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::OAK_LEAVES_LIGHT_COLOR),
                is_solid: true,
                drops_self: true,
                name: "OakLeavesLight",
                density: 0.1,
            },

            VoxelType::OakLeavesDark => VoxelProperties {
                hardness: 0.2,
                color: rgb(config::OAK_LEAVES_DARK_COLOR),
                is_solid: true,
                drops_self: true,
                name: "OakLeavesDark",
                density: 0.1,
            },
        }
    }

    /// Verifica si este voxel es sólido (tiene colisión).
    ///
    /// Útil para optimización: evita llamar a `properties()` completo.
    #[inline]
    pub fn is_solid(&self) -> bool {
        !matches!(self, VoxelType::Air)
    }

    /// ¿Bloquea el movimiento? El follaje (pasto/arbustos/flores) se ve pero se
    /// atraviesa, así que el colisionador del chunk lo ignora: es sólido para el
    /// render, no para la física.
    #[inline]
    pub fn is_collidable(&self) -> bool {
        self.is_solid()
            && !matches!(
                self,
                VoxelType::Foliage
                    | VoxelType::Bush
                    | VoxelType::DesertGrass
                    | VoxelType::DesertBush
                    | VoxelType::Water
                    | VoxelType::Fern
                    | VoxelType::RedFlower
                    | VoxelType::YellowFlower
                    | VoxelType::VioletFlower
                    | VoxelType::SnowBush
                    | VoxelType::WillowLeaves
                    | VoxelType::WillowLeavesMid
                    | VoxelType::WillowLeavesDeep
                    | VoxelType::HangingMoss
                    | VoxelType::BushLight
            )
    }

    /// ¿Es agua? El agua es "sólida" para el render (se ve) pero se maneja en su
    /// propia malla translúcida y no colisiona; el mesher la trata aparte.
    #[inline]
    pub fn is_water(&self) -> bool {
        matches!(self, VoxelType::Water)
    }

    /// Verifica si este voxel es aire.
    // Contraparte de conversión segura de `#[repr(u8)]`, para serialización/red (aún no conectado).
    #[allow(dead_code)]
    #[inline]
    pub fn is_air(&self) -> bool {
        matches!(self, VoxelType::Air)
    }

    /// Convierte un u8 a VoxelType de forma segura.
    /// Valores fuera de rango retornan Air.
    #[allow(dead_code)]
    #[inline]
    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => VoxelType::Air,
            1 => VoxelType::Dirt,
            2 => VoxelType::Stone,
            3 => VoxelType::Wood,
            4 => VoxelType::Metal,
            5 => VoxelType::Grass,
            6 => VoxelType::Sand,
            7 => VoxelType::Leaves,
            8 => VoxelType::Foliage,
            9 => VoxelType::Bush,
            10 => VoxelType::PineNeedles,
            11 => VoxelType::BirchLeaves,
            12 => VoxelType::PineWood,
            13 => VoxelType::Cactus,
            14 => VoxelType::DesertGrass,
            15 => VoxelType::DesertBush,
            16 => VoxelType::Snow,
            17 => VoxelType::Ice,
            18 => VoxelType::WhiteWood,
            19 => VoxelType::WhiteLeaves,
            20 => VoxelType::Water,
            21 => VoxelType::Mud,
            22 => VoxelType::MangroveWood,
            23 => VoxelType::MangroveLeaves,
            24 => VoxelType::Fern,
            25 => VoxelType::RedFlower,
            26 => VoxelType::YellowFlower,
            27 => VoxelType::VioletFlower,
            28 => VoxelType::SnowBush,
            29 => VoxelType::BirchWood,
            30 => VoxelType::BirchBark,
            31 => VoxelType::BirchLeavesDark,
            32 => VoxelType::WillowLeaves,
            33 => VoxelType::WillowLeavesMid,
            34 => VoxelType::WillowLeavesDeep,
            35 => VoxelType::MapleLeavesOrange,
            36 => VoxelType::MapleLeavesRed,
            37 => VoxelType::MapleLeavesGold,
            38 => VoxelType::BirchLeavesLight,
            39 => VoxelType::MapleLeavesDark,
            40 => VoxelType::DarkWood,
            41 => VoxelType::AncientLeavesLight,
            42 => VoxelType::AncientLeaves,
            43 => VoxelType::AncientLeavesDark,
            44 => VoxelType::HangingMoss,
            45 => VoxelType::BushLight,
            46 => VoxelType::OakLeavesLight,
            47 => VoxelType::OakLeavesDark,
            _ => VoxelType::Air,
        }
    }

    /// Elige el tipo de voxel según su PROFUNDIDAD bajo la superficie.
    ///
    /// Capas tipo Minecraft, independientes de la altura absoluta: la
    /// superficie es siempre pasto/tierra (excavable con pala), y la piedra
    /// solo aparece en profundidad. Esto evita que valles bajos queden
    /// cubiertos de piedra indestructible.
    ///
    /// # Parámetros
    /// - `density`: densidad del voxel (`<= 0` = aire)
    /// - `depth_below_surface`: metros bajo la superficie del terreno
    pub fn from_depth(density: f32, depth_below_surface: f32, kind: WorldKind) -> Self {
        if density <= 0.0 {
            return VoxelType::Air;
        }
        match kind {
            WorldKind::Normal | WorldKind::Test | WorldKind::Benchmark => {
                if depth_below_surface < 0.1 {
                    VoxelType::Grass // Capa superior (~1 voxel)
                } else if depth_below_surface < 0.5 {
                    VoxelType::Dirt // Tierra bajo el pasto (~4 voxels)
                } else {
                    VoxelType::Stone // Roca en profundidad
                }
            }
            WorldKind::Desert => {
                if depth_below_surface < 1.0 {
                    VoxelType::Sand // Arena en superficie (~10 voxels)
                } else {
                    VoxelType::Stone // Roca bajo la arena
                }
            }
            WorldKind::Ice => {
                if depth_below_surface < 0.1 {
                    VoxelType::Snow // Nieve en superficie (~1 voxel)
                } else if depth_below_surface < 0.5 {
                    VoxelType::Ice // Hielo bajo la nieve (~4 voxels)
                } else {
                    VoxelType::Stone // Roca en profundidad
                }
            }
            WorldKind::Mangrove => {
                if depth_below_surface < 0.3 {
                    VoxelType::Mud // Fango en la superficie (llanura de marea)
                } else if depth_below_surface < 0.8 {
                    VoxelType::Sand // Arena bajo el fango
                } else {
                    VoxelType::Stone // Roca en profundidad
                }
            }
        }
    }
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_voxel_type_size() {
        // Verificar que VoxelType usa solo 1 byte
        assert_eq!(std::mem::size_of::<VoxelType>(), 1);
    }

    #[test]
    fn test_air_is_not_solid() {
        assert!(!VoxelType::Air.is_solid());
        assert!(VoxelType::Air.is_air());
    }

    #[test]
    fn test_stone_is_solid() {
        assert!(VoxelType::Stone.is_solid());
        assert!(!VoxelType::Stone.is_air());
    }

    #[test]
    fn test_hardness_values() {
        assert_eq!(VoxelType::Air.properties().hardness, 0.0);
        assert_eq!(VoxelType::Dirt.properties().hardness, 1.0);
        assert_eq!(VoxelType::Stone.properties().hardness, 5.0);
        assert_eq!(VoxelType::Metal.properties().hardness, 10.0);
    }

    #[test]
    fn test_from_depth_surface_is_grass() {
        assert_eq!(
            VoxelType::from_depth(1.0, 0.0, WorldKind::Normal),
            VoxelType::Grass
        );
    }

    #[test]
    fn test_from_depth_just_below_surface_is_dirt() {
        assert_eq!(
            VoxelType::from_depth(1.0, 0.3, WorldKind::Normal),
            VoxelType::Dirt
        );
    }

    #[test]
    fn test_from_depth_deep_is_stone() {
        assert_eq!(
            VoxelType::from_depth(1.0, 1.0, WorldKind::Normal),
            VoxelType::Stone
        );
    }

    #[test]
    fn test_from_depth_air_when_no_density() {
        assert_eq!(
            VoxelType::from_depth(-1.0, 0.0, WorldKind::Normal),
            VoxelType::Air
        );
    }

    #[test]
    fn test_from_depth_desert_surface_is_sand() {
        assert_eq!(
            VoxelType::from_depth(1.0, 0.0, WorldKind::Desert),
            VoxelType::Sand
        );
    }
}
