//! # Modulo de Voxels
//!
//! Sistema de terreno basado en voxels con greedy meshing optimizado
//!
//! ## Estructura
//! - 'greedy_meshing': Algoritmo de meshing optimizado que reduce triangulos 70-95%
//! - 'voxel_types': Define los tipos de materiales y sus propiedades
//! - 'tools': Herramientas para interactuar con voxels
//! - 'destruction': Sistema de destruccion de voxels
//! - 'lod_system': Sistema de nivel de detalle (LOD) para chunks
//! - 'dynamic_chunks': Chunks base de 32³ con generacion de terreno

pub mod biomes;
pub mod chunk_loading;
pub mod destruction;
pub mod dynamic_chunks;
pub mod far_terrain;
pub mod frustum_culling;
pub mod greedy_meshing;
pub mod lod_chunks;
pub mod lod_system;
pub mod membership;
// Espejo en Rust de la tabla `SPREADS` del shader de paleta (los valores por
// material). Documentación/spec testeada; el render usa el WGSL, no esto — de ahí
// el allow.
#[allow(dead_code)]
pub mod palette;
pub mod palette_material;
// Referencia en Rust del trazado del terreno lejano; el render usará su port a
// WGSL, así que en el binario aún no lo llama nadie.
#[allow(dead_code)]
pub mod raymarch;
pub mod raycast_trees;
pub mod spatial_hash;
pub mod tools;
pub mod voxel_color;
pub mod voxel_types;

pub use biomes::*;
pub use chunk_loading::*;
pub use destruction::*;
pub use dynamic_chunks::BaseChunk;
pub use frustum_culling::*;
pub use greedy_meshing::*;
pub use lod_chunks::*;
pub use lod_system::*;
pub use palette_material::*;
pub use spatial_hash::*;
pub use tools::*;
pub use voxel_color::*;
pub use voxel_types::*;
