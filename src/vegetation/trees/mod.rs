//! Árboles: geometría compartida, colocación determinista y una plantilla por
//! especie. Para añadir una especie nueva: crea `<especie>.rs` con su
//! `*_template`, declárala abajo, y añádela al `match` de `place_trees` (y al
//! `TreeKind`) en `placement.rs`.

mod birch;
mod bush;
mod cactus;
mod mangrove;
mod oak;
mod pine;
mod placement;
mod props;
mod realistic_oak;
mod voxelize;
mod white_tree;
mod willow;

// API pública del módulo (los paths `crate::vegetation::trees::*` siguen válidos).
pub use placement::{
    place_trees, tree_ceiling_for_chunk, tree_in_cell, TreeKind, TREE_CELL_SIZE,
};

// Public bound used by template validation and documented canopy contracts.
#[allow(unused_imports)]
pub use placement::MAX_CANOPY_RADIUS;
