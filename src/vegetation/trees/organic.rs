//! Árboles con detalle a escala de voxel (10 cm): tronco retorcido con surcos y
//! raíces, ramas curvas y copas de matas de hojas. Cada especie es un `Spec`.
//!
//! El tono de las hojas cambia por mata, no por voxel: así el greedy meshing
//! todavía fusiona y el detalle fino lo pone la paleta del shader, sin coste.

use super::voxelize::{cell_hash, next_rand, rand01, voxelize_tapered, Clip, TreeVoxel};
use crate::voxel::VoxelType;
use bevy::prelude::*;
use std::f32::consts::{PI, TAU};

/// Tonos de una copa: a la luz, medio y en sombra.
#[derive(Clone, Copy)]
pub struct LeafTones {
    pub light: VoxelType,
    pub mid: VoxelType,
    pub dark: VoxelType,
}

/// Proporciones de una especie, en fracciones de la altura total.
pub struct Spec {
    pub wood: VoxelType,
    /// Surcos del tronco (o manchas, en el abedul).
    pub groove: VoxelType,
    pub leaves: LeafTones,
    /// Radio del tronco a media altura.
    pub girth: f32,
    /// Cuánto se abren las raíces (0 = nada).
    pub flare: f32,
    /// Vueltas que dan los surcos y curva del tronco.
    pub twist: f32,
    pub bend: f32,
    /// Altura a la que se abre en ramas.
    pub fork: f32,
    pub limbs: u32,
    /// Largo horizontal de las ramas.
    pub spread: f32,
    /// Altura de la copa más baja.
    pub crown_from: f32,
    /// Radio de cada mata; 0 = árbol muerto, sin hojas.
    pub clump: f32,
    /// Musgo colgando bajo las matas.
    pub has_moss: bool,
}

/// Mata de hojas: muchos mechones redondos sobre un elipsoide achatado.
pub fn add_clump(
    center: Vec3,
    radius: Vec3,
    leaves: LeafTones,
    seed: u32,
    clip: Clip,
    out: &mut Vec<TreeVoxel>,
) {
    let tuft = (radius.x * 0.27).clamp(1.6, 5.0);
    let margin = radius + tuft * 1.4;
    if (center - margin).cmpgt(clip.max.as_vec3()).any() || (center + margin).cmplt(clip.min.as_vec3()).any() {
        return;
    }
    // Reparto uniforme sobre la esfera (espiral de Fibonacci).
    let count = (5.2 * (radius.x / tuft).powi(2)).max(8.0) as u32;
    for i in 0..count {
        let h = cell_hash(IVec3::new(i as i32, 7, 3), seed);
        let up = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
        if up < -0.25 {
            break; // el vientre queda abierto y en sombra
        }
        let ring = (1.0 - up * up).sqrt();
        let angle = i as f32 * 2.399_963 + (h & 0xff) as f32 / 255.0 * 0.9;
        let push = 0.80 + 0.28 * ((h >> 8) & 0xff) as f32 / 255.0;
        let at = center + Vec3::new(angle.cos() * ring, up, angle.sin() * ring) * radius * push;
        let r = tuft * (0.8 + 0.55 * ((h >> 16) & 0xff) as f32 / 255.0);
        let luck = ((h >> 24) & 0xff) as f32 / 255.0 - 0.5;
        add_tuft(at, r, up * 0.6 + luck * 0.5, leaves, clip, out);
    }
    // Relleno oscuro: se entrevé entre los mechones.
    let core = radius * 0.86;
    let lo = (center - core).floor().as_ivec3().max(clip.min);
    let hi = (center + core).ceil().as_ivec3().min(clip.max);
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                let offset = IVec3::new(x, y, z);
                let p = (offset.as_vec3() - center) / core;
                if p.length_squared() <= 1.0 && p.y > -0.30 {
                    out.push(TreeVoxel { offset, voxel_type: leaves.dark });
                }
            }
        }
    }
}

/// Mechón: esfera algo achatada, clara arriba y oscura abajo. `tone` lo aclara
/// u oscurece entero.
fn add_tuft(center: Vec3, r: f32, tone: f32, leaves: LeafTones, clip: Clip, out: &mut Vec<TreeVoxel>) {
    let lo = (center - r).floor().as_ivec3().max(clip.min);
    let hi = (center + r).ceil().as_ivec3().min(clip.max);
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                let offset = IVec3::new(x, y, z);
                let p = (offset.as_vec3() - center) / r;
                if p.x * p.x + p.y * p.y * 1.5 + p.z * p.z > 1.0 {
                    continue;
                }
                let light = tone + p.y * 0.75;
                let voxel_type = if light > 0.50 {
                    leaves.light
                } else if light > -0.12 {
                    leaves.mid
                } else {
                    leaves.dark
                };
                out.push(TreeVoxel { offset, voxel_type });
            }
        }
    }
}

/// Curva del eje del tronco a la fracción `t` de su altura.
struct Axis {
    height: f32,
    bend: f32,
    angle: f32,
}
impl Axis {
    fn at(&self, t: f32) -> Vec3 {
        // Media onda: sale hacia un lado y vuelve, como un tronco viejo.
        let sway = (t * PI * 1.5).sin() * self.bend;
        Vec3::new(self.angle.cos() * sway, t * self.height, self.angle.sin() * sway)
    }
}

/// Tronco: secciones horizontales con lóbulos que giran al subir (surcos) y se
/// abren en raíces al llegar al suelo.
fn add_trunk(axis: &Axis, spec: &Spec, h: f32, seed: u32, clip: Clip, out: &mut Vec<TreeVoxel>) {
    const LOBES: f32 = 5.0;
    let girth = spec.girth * h;
    let phase = (seed % 628) as f32 / 100.0;
    let top = axis.height as i32;
    let is_birch = spec.wood == VoxelType::BirchWood;
    for y in (-5).max(clip.min.y)..=top.min(clip.max.y) {
        let t = (y as f32 / axis.height).clamp(0.0, 1.0);
        let c = axis.at(t);
        let taper = girth * (1.18 - 0.42 * t);
        let flare = spec.flare * h * (-(y.max(0) as f32) / (h * 0.055)).exp();
        let reach = taper * 1.2 + flare;
        let lo = ((c - reach).floor().as_ivec3()).max(clip.min);
        let hi = ((c + reach).ceil().as_ivec3()).min(clip.max);
        for x in lo.x..=hi.x {
            for z in lo.z..=hi.z {
                let d = Vec2::new(x as f32 - c.x, z as f32 - c.z);
                let angle = d.y.atan2(d.x) + phase + t * spec.twist * TAU;
                let lobe = (angle * LOBES).cos(); // 1 cresta, −1 surco
                // Raíces de largo desigual: no todas las crestas llegan igual.
                let root = lobe.max(0.0).powi(2) * (0.65 + 0.35 * (angle * 2.0 + phase).cos());
                let r = taper * (1.0 + 0.13 * lobe + 0.05 * (angle * 11.0).cos()) + flare * root;
                let dist = d.length();
                if dist > r {
                    continue;
                }
                let offset = IVec3::new(x, y, z);
                let is_groove = if is_birch {
                    // Marcas cortas y horizontales.
                    let side = ((angle / TAU * 7.0).floor() as i32).rem_euclid(7);
                    cell_hash(IVec3::new(side, y.div_euclid(2), 1), seed) % 100 < 13
                } else {
                    lobe < -0.55 && dist > r - 1.6
                };
                out.push(TreeVoxel { offset, voxel_type: if is_groove { spec.groove } else { spec.wood } });
            }
        }
    }
}

/// Rama curva de `a` a `b` que sale en la dirección de `pull` y se afina.
fn add_limb(a: Vec3, b: Vec3, pull: Vec3, r: (f32, f32), wood: VoxelType, clip: Clip, out: &mut Vec<TreeVoxel>) {
    const STEPS: usize = 7;
    let first = out.len();
    let point = |t: f32| a.lerp(pull, t).lerp(pull.lerp(b, t), t);
    for i in 0..STEPS {
        let (t0, t1) = (i as f32 / STEPS as f32, (i + 1) as f32 / STEPS as f32);
        let radius = |t: f32| (r.0 + (r.1 - r.0) * t).max(0.7);
        voxelize_tapered(point(t0), point(t1), radius(t0), radius(t1), clip, out);
    }
    for v in &mut out[first..] {
        v.voxel_type = wood;
    }
}

/// Hebras de musgo de un voxel de ancho bajo una mata.
fn add_moss(center: Vec3, radius: Vec3, seed: u32, clip: Clip, out: &mut Vec<TreeVoxel>) {
    for i in 0..(radius.x * 0.55) as i32 {
        let h = cell_hash(IVec3::new(i, 1, 9), seed);
        let angle = (h % 628) as f32 / 100.0;
        let d = radius.x * (0.45 + 0.45 * ((h >> 10) % 100) as f32 / 100.0);
        let x = (center.x + angle.cos() * d).round() as i32;
        let z = (center.z + angle.sin() * d).round() as i32;
        if x < clip.min.x || x > clip.max.x || z < clip.min.z || z > clip.max.z {
            continue;
        }
        let top = (center.y - radius.y * 0.2) as i32;
        let bottom = (top - 5 - ((h >> 18) % 16) as i32).max(8);
        for y in bottom.max(clip.min.y)..=top.min(clip.max.y) {
            out.push(TreeVoxel { offset: IVec3::new(x, y, z), voxel_type: VoxelType::HangingMoss });
        }
    }
}

/// Alcance horizontal máximo de un árbol de `height` voxels.
pub fn organic_reach(spec: &Spec, height: i32) -> i32 {
    let h = height as f32;
    (h * (spec.spread * 1.1 + spec.clump * 2.1 + spec.bend)).ceil() as i32 + 3
}

/// Árbol de `height` voxels en total.
pub fn organic_template(spec: &Spec, rng_seed: u32, height: i32, clip: Clip) -> Vec<TreeVoxel> {
    let rng = &mut (rng_seed | 1);
    let h = height as f32;
    let mut out = Vec::new();
    let axis = Axis { height: h * spec.fork, bend: h * spec.bend, angle: rand01(rng) * TAU };
    add_trunk(&axis, spec, h, next_rand(rng), clip, &mut out);
    let fork = axis.at(1.0);
    let limb_r = spec.girth * h * 0.62;

    let mut clumps: Vec<(Vec3, Vec3, u32)> = Vec::new();
    let mut clump = |at: Vec3, scale: f32, rng: &mut u32| {
        let r = spec.clump * h * scale * (0.85 + 0.3 * rand01(rng));
        let radius = Vec3::new(r, r * 0.62, r);
        // Ni por encima de la altura del árbol ni pegada al suelo.
        let y = at.y.min(h - radius.y * 1.1 - 6.0);
        clumps.push((at.with_y(y), radius, next_rand(rng)));
    };
    let first_angle = rand01(rng) * TAU;
    for i in 0..spec.limbs {
        let up = (i as f32 + 0.5) / spec.limbs as f32; // 0 rama baja, 1 alta
        let angle = first_angle + i as f32 * 2.4 + (rand01(rng) - 0.5) * 0.5;
        let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
        let len = h * spec.spread * (1.0 - 0.62 * up) * (0.8 + 0.3 * rand01(rng));
        let end_y = h * (spec.crown_from + (0.90 - spec.crown_from) * up);
        // Las ramas bajas nacen del tronco, antes de la horquilla.
        let start = axis.at((0.62 + 0.5 * up).min(1.0));
        let end = Vec3::new(fork.x, 0.0, fork.z) + dir * len + Vec3::Y * end_y;
        let pull = start + dir * len * 0.65 + Vec3::Y * (end_y - start.y) * 0.25;
        add_limb(start, end, pull, (limb_r * (0.75 + 0.25 * up), limb_r * 0.28), spec.wood, clip, &mut out);
        clump(end + Vec3::Y * h * 0.015, 1.0, rng);

        // Dos ramillas por rama, con matas más pequeñas a distinta altura.
        for side in [-1.0f32, 1.0] {
            let split = start.lerp(pull, 0.45).lerp(pull.lerp(end, 0.45), 0.45);
            let turn = angle + side * (0.55 + 0.35 * rand01(rng));
            let out_dir = Vec3::new(turn.cos(), 0.0, turn.sin());
            let tip = split + out_dir * len * (0.42 + 0.2 * rand01(rng)) + Vec3::Y * h * (0.03 + 0.09 * rand01(rng));
            let bow = split.lerp(tip, 0.6) - Vec3::Y * h * 0.015;
            add_limb(split, tip, bow, (limb_r * 0.36, limb_r * 0.16), spec.wood, clip, &mut out);
            clump(tip + Vec3::Y * h * 0.01, 0.66, rng);
        }
    }
    if spec.clump == 0.0 {
        return out;
    }
    // Hojas después de la madera: al estampar, la madera gana los solapes.
    for &(at, radius, seed) in &clumps {
        add_clump(at, radius, spec.leaves, seed, clip, &mut out);
    }
    if spec.has_moss {
        for &(at, radius, seed) in &clumps {
            add_moss(at, radius, seed, clip, &mut out);
        }
    }
    out
}

/// Abedul: esbelto, blanco con marcas, matas pequeñas y ramas que suben.
pub fn birch_spec() -> Spec {
    Spec {
        wood: VoxelType::BirchWood,
        groove: VoxelType::BirchBark,
        leaves: LeafTones { light: VoxelType::BirchLeavesLight, mid: VoxelType::BirchLeaves, dark: VoxelType::BirchLeavesDark },
        girth: 0.021,
        flare: 0.020,
        twist: 0.0,
        bend: 0.025,
        fork: 0.66,
        limbs: 6,
        spread: 0.17,
        crown_from: 0.42,
        clump: 0.095,
        has_moss: false,
    }
}

/// Arce en otoño: copa redonda, ancha y densa. `seed` elige el color dominante.
pub fn maple_spec(seed: u32) -> Spec {
    let (gold, orange, red) = (VoxelType::MapleLeavesGold, VoxelType::MapleLeavesOrange, VoxelType::MapleLeavesRed);
    let leaves = if (seed >> 5) % 3 == 0 {
        LeafTones { light: orange, mid: red, dark: VoxelType::MapleLeavesDark }
    } else {
        LeafTones { light: gold, mid: orange, dark: red }
    };
    Spec {
        wood: VoxelType::Wood,
        groove: VoxelType::DarkWood,
        leaves,
        girth: 0.034,
        flare: 0.045,
        twist: 0.15,
        bend: 0.02,
        fork: 0.38,
        limbs: 6,
        spread: 0.25,
        crown_from: 0.44,
        clump: 0.125,
        has_moss: false,
    }
}

/// Roble: tronco robusto y copa ancha en cúpula. `seed` elige entre copa baja y
/// abierta o más alta y recogida.
pub fn oak_spec(seed: u32) -> Spec {
    let base = Spec {
        wood: VoxelType::Wood,
        groove: VoxelType::DarkWood,
        leaves: LeafTones { light: VoxelType::OakLeavesLight, mid: VoxelType::Leaves, dark: VoxelType::OakLeavesDark },
        girth: 0.042,
        flare: 0.065,
        twist: 0.12,
        bend: 0.025,
        fork: 0.36,
        limbs: 6,
        spread: 0.30,
        crown_from: 0.46,
        clump: 0.125,
        has_moss: false,
    };
    if (seed >> 5) % 2 == 0 {
        base
    } else {
        Spec { fork: 0.44, limbs: 7, spread: 0.24, crown_from: 0.50, ..base }
    }
}

/// Árbol muerto: el roble sin hojas, más torcido.
pub fn dead_spec() -> Spec {
    Spec { girth: 0.040, twist: 0.6, bend: 0.06, limbs: 5, spread: 0.26, clump: 0.0, ..oak_spec(0) }
}

/// Árbol viejo: tronco enorme con raíces y musgo. `seed` elige entre tres
/// siluetas: retorcido, abierto en horquilla o con ramas bajas en repisa.
pub fn ancient_spec(seed: u32) -> Spec {
    let base = Spec {
        wood: VoxelType::Wood,
        groove: VoxelType::DarkWood,
        leaves: LeafTones { light: VoxelType::AncientLeavesLight, mid: VoxelType::AncientLeaves, dark: VoxelType::AncientLeavesDark },
        girth: 0.062,
        flare: 0.125,
        twist: 0.35,
        bend: 0.03,
        fork: 0.42,
        limbs: 6,
        spread: 0.33,
        crown_from: 0.50,
        clump: 0.125,
        has_moss: true,
    };
    match (seed >> 5) % 3 {
        0 => Spec { twist: 1.1, bend: 0.075, fork: 0.50, limbs: 5, spread: 0.29, crown_from: 0.56, ..base },
        1 => Spec { fork: 0.30, crown_from: 0.54, spread: 0.32, has_moss: false, ..base },
        _ => Spec { girth: 0.070, flare: 0.14, fork: 0.50, limbs: 8, spread: 0.36, crown_from: 0.34, clump: 0.11, ..base },
    }
}

/// Arbusto frondoso: 3–5 matas atravesables, lisas o salpicadas de flores.
pub fn leafy_bush_template(rng_seed: u32, radius: i32, clip: Clip) -> Vec<TreeVoxel> {
    let rng = &mut (rng_seed | 1);
    let r = radius as f32;
    let leaves = LeafTones { light: VoxelType::BushLight, mid: VoxelType::Fern, dark: VoxelType::Bush };
    let mut out = Vec::new();

    // Flores sueltas en la superficie: van antes para ganar el solape.
    let flower = [VoxelType::RedFlower, VoxelType::YellowFlower, VoxelType::VioletFlower]
        .get((next_rand(rng) >> 8) as usize % 6)
        .copied();
    let main = Vec3::new(r * 0.62, r * 0.55, r * 0.62);
    let middle = Vec3::Y * r * 0.42;
    if let Some(voxel_type) = flower {
        for _ in 0..radius * 3 {
            let (angle, up) = (rand01(rng) * TAU, 0.1 + 0.85 * rand01(rng));
            let ring = (1.0f32 - up * up).sqrt();
            let p = middle + Vec3::new(angle.cos() * ring, up, angle.sin() * ring) * main * 1.22;
            out.push(TreeVoxel { offset: p.round().as_ivec3(), voxel_type });
        }
    }
    add_clump(middle, main, leaves, next_rand(rng), clip, &mut out);
    let around = 2 + next_rand(rng) % 3;
    let first_angle = rand01(rng) * TAU;
    for i in 0..around {
        let angle = first_angle + i as f32 * TAU / around as f32;
        let size = r * (0.30 + 0.12 * rand01(rng));
        let at = Vec3::new(angle.cos(), 0.0, angle.sin()) * (r * 0.9 - size) + Vec3::Y * size * 0.7;
        add_clump(at, Vec3::new(size, size * 0.85, size), leaves, next_rand(rng), clip, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leafy_bushes_are_walk_through() {
        let bush = leafy_bush_template(7, 8, Clip::ALL);
        assert!(bush.iter().all(|v| !v.voxel_type.is_collidable()));
    }
}
