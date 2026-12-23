// Analytic tree LOD. A batch contains many boxes with per-tree flat attributes.
#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::view,
    pbr_types::{pbr_input_new, STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT},
    pbr_functions::{apply_pbr_lighting, calculate_view, main_pass_post_lighting_processing},
}
#import voxel::palette::{palette_color, voxel_cell}

struct TreeColors {
    wood: vec4<f32>, pine_wood: vec4<f32>, leaves: vec4<f32>, needles: vec4<f32>,
    white_wood: vec4<f32>, white_leaves: vec4<f32>, cactus: vec4<f32>,
    birch_wood: vec4<f32>, birch_leaves: vec4<f32>,
    willow_leaves: vec4<f32>, willow_leaves_deep: vec4<f32>,
};
// Shape codes, = proxy_shape() in raycast_trees.rs.
// 0 = pine (the default branch).
const OAK: u32 = 1u;
const SNOWY_PINE: u32 = 2u;
const WHITE_BIRCH: u32 = 3u;
const CACTUS: u32 = 4u;
const BIRCH: u32 = 5u;
const WILLOW: u32 = 6u;
@group(#{MATERIAL_BIND_GROUP}) @binding(100) var<uniform> colors: TreeColors;

struct Vertex {
    @builtin(instance_index) instance: u32,
    @location(0) position: vec3<f32>,
    @location(1) tree: vec4<f32>,
    @location(2) species: vec2<f32>,
};
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) @interpolate(flat) tree: vec4<f32>,
    @location(2) @interpolate(flat) shape: u32,
    // Half width of the bounding box, as a fraction of tree height.
    @location(3) @interpolate(flat) half_width: f32,
};
@vertex
fn vertex(v: Vertex) -> VertexOutput {
    let transform = mesh_functions::get_world_from_local(v.instance);
    let world = mesh_functions::mesh_position_local_to_world(transform, vec4<f32>(v.position, 1.0));
    let base = mesh_functions::mesh_position_local_to_world(transform, vec4<f32>(v.tree.xyz, 1.0));
    var out: VertexOutput;
    out.position = view.clip_from_world * world;
    out.world_position = world.xyz;
    out.tree = vec4<f32>(base.xyz, v.tree.w);
    out.shape = u32(v.species.x);
    out.half_width = v.species.y;
    return out;
}
struct Hit { t: f32, normal: vec3<f32>, id: u32 };
const MISS: f32 = 1e30;
fn closer(a: Hit, b: Hit) -> Hit {
    if (b.t < a.t) { return b; }
    return a;
}
// Slabs also handle origins inside the shape by returning the exit surface.
fn box_hit(o: vec3<f32>, d: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>, id: u32) -> Hit {
    var near = -MISS;
    var far = MISS;
    var nn = vec3<f32>(0.0);
    var nf = nn;
    for (var a = 0; a < 3; a++) {
        if (abs(d[a]) < 1e-8) {
            if (o[a] < lo[a] || o[a] > hi[a]) { return Hit(MISS, nn, id); }
        } else {
            let t0 = (lo[a] - o[a]) / d[a];
            let t1 = (hi[a] - o[a]) / d[a];
            if (min(t0,t1) > near) {
                near = min(t0,t1); nn = vec3<f32>(0.0); nn[a] = -sign(d[a]);
            }
            if (max(t0,t1) < far) {
                far = max(t0,t1); nf = vec3<f32>(0.0); nf[a] = sign(d[a]);
            }
        }
    }
    if (near > far || far < 0.0) { return Hit(MISS, nn, id); }
    if (near >= 0.0) { return Hit(near, nn, id); }
    return Hit(far, nf, id);
}
// Finite upright cone, including its bottom cap. Solve the quadratic exactly.
fn cone_hit(o: vec3<f32>, d: vec3<f32>, bottom: f32, top: f32, radius: f32) -> Hit {
    let k = radius / (top-bottom);
    let k2 = k*k;
    let y = top-o.y;
    let a = dot(d.xz,d.xz)-k2*d.y*d.y;
    let b = 2.0*(dot(o.xz,d.xz)+k2*y*d.y);
    let c = dot(o.xz,o.xz)-k2*y*y;
    var roots = vec2<f32>(MISS);
    if (abs(a) < 1e-7) {
        if (abs(b) > 1e-7) { roots.x = -c/b; }
    } else {
        let discriminant = b*b-4.0*a*c;
        if (discriminant >= 0.0) {
            // Stable quadratic formula avoids cancellation for distant trees.
            let sign_b = select(-1.0, 1.0, b >= 0.0);
            let q = -0.5*(b+sign_b*sqrt(discriminant));
            if (abs(q) > 1e-12) { roots = vec2<f32>(q/a,c/q); }
            else { roots.x = -b/(2.0*a); }
        }
    }
    var hit = Hit(MISS, vec3<f32>(0.0,1.0,0.0), 10u);
    for (var i=0; i<2; i++) {
        let t=roots[i];
        let p=o+d*t;
        if (t >= 0.0 && t < hit.t && p.y >= bottom && p.y <= top) {
            let n=vec3<f32>(p.x,k2*(top-p.y),p.z);
            // At the exact apex the gradient vanishes.
            var normal=vec3<f32>(0.0,1.0,0.0);
            if (length(n)>1e-8) { normal=normalize(n); }
            hit=Hit(t,normal,10u);
        }
    }
    if (abs(d.y)>1e-8) {
        let t=(bottom-o.y)/d.y;
        let p=o.xz+d.xz*t;
        if (t>=0.0 && t<hit.t && dot(p,p)<=radius*radius) {
            hit=Hit(t,vec3<f32>(0.0,-1.0,0.0),10u);
        }
    }
    return hit;
}
struct FragmentOutput { @location(0) color: vec4<f32>, @builtin(frag_depth) depth: f32 };
@fragment
fn fragment(v: VertexOutput) -> FragmentOutput {
#ifdef PROFILE_SKIP_FRAGMENT
    discard;
    return FragmentOutput();
#else

    let d=normalize(v.world_position-view.world_position);
    // Rebase at the proxy entry to keep cone coefficients small at distance.
    let camera_o=(view.world_position-v.tree.xyz)/v.tree.w;
    let lo=vec3<f32>(-v.half_width,0.0,-v.half_width);
    let hi=vec3<f32>(v.half_width,1.0,v.half_width);
    let bounds=box_hit(camera_o,d,lo,hi,0u);
    var offset=bounds.t;
    if (all(camera_o>=lo) && all(camera_o<=hi)) { offset=0.0; }
    if (offset>=MISS) { discard; }
    let o=camera_o+d*offset;
    var hit: Hit;
    if (v.shape==OAK) {
        hit=box_hit(o,d,vec3<f32>(-0.04,0.0,-0.04),vec3<f32>(0.04,0.4,0.04),3u);
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.22,0.38,-0.22),vec3<f32>(0.22,0.78,0.22),7u));
    } else if (v.shape==WILLOW) {
        // Bright caps over darker hanging curtains.
        hit=box_hit(o,d,vec3<f32>(-0.06,0.0,-0.06),vec3<f32>(0.06,0.45,0.06),3u);
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.50,0.14,-0.22),vec3<f32>(-0.16,0.42,0.18),34u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.50,0.42,-0.22),vec3<f32>(-0.16,0.58,0.18),32u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(0.14,0.18,-0.34),vec3<f32>(0.49,0.46,0.06),34u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(0.14,0.46,-0.34),vec3<f32>(0.49,0.62,0.06),32u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.14,0.16,0.14),vec3<f32>(0.24,0.44,0.49),34u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.14,0.44,0.14),vec3<f32>(0.24,0.60,0.49),32u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.26,0.48,-0.28),vec3<f32>(0.26,0.74,0.24),34u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.26,0.74,-0.28),vec3<f32>(0.26,0.95,0.24),32u));
    } else if (v.shape==BIRCH) {
        // Stacked boxes, like the near crown.
        hit=box_hit(o,d,vec3<f32>(-0.03,0.0,-0.03),vec3<f32>(0.03,0.55,0.03),29u);
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.20,0.42,-0.08),vec3<f32>(0.06,0.60,0.12),11u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.04,0.46,-0.18),vec3<f32>(0.20,0.64,0.08),11u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.13,0.55,-0.13),vec3<f32>(0.13,0.82,0.13),11u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.09,0.80,-0.08),vec3<f32>(0.08,1.0,0.09),11u));
    } else if (v.shape==WHITE_BIRCH) {
        // Trunk ~50 voxels, crown radius ~7 around its top.
        hit=box_hit(o,d,vec3<f32>(-0.035,0.0,-0.035),vec3<f32>(0.035,0.80,0.035),18u);
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.10,0.76,-0.10),vec3<f32>(0.10,1.0,0.10),19u));
    } else if (v.shape==CACTUS) {
        // Body plus one arm on each side.
        hit=box_hit(o,d,vec3<f32>(-0.05,0.0,-0.05),vec3<f32>(0.05,1.0,0.05),13u);
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.17,0.40,-0.035),vec3<f32>(0.17,0.47,0.035),13u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(-0.17,0.40,-0.035),vec3<f32>(-0.10,0.82,0.035),13u));
        hit=closer(hit,box_hit(o,d,vec3<f32>(0.10,0.40,-0.035),vec3<f32>(0.17,0.82,0.035),13u));
    } else {
        hit=box_hit(o,d,vec3<f32>(-0.03,0.0,-0.03),vec3<f32>(0.03,0.35,0.03),12u);
        hit=closer(hit,cone_hit(o,d,0.25,0.58,0.22));
        hit=closer(hit,cone_hit(o,d,0.48,0.80,0.17));
        hit=closer(hit,cone_hit(o,d,0.70,1.00,0.11));
        // Same silhouette, Ice biome materials.
        if (v.shape==SNOWY_PINE) { hit.id=select(19u,18u,hit.id==12u); }
    }
    if (hit.t>=MISS) { discard; }
    let world_hit=v.tree.xyz+(o+d*hit.t)*v.tree.w;
    let clip=view.clip_from_world*vec4<f32>(world_hit,1.0);
    if (clip.w<=0.0 || clip.z>clip.w || clip.z<0.0) { discard; }
    // Base colours are supplied by the same voxel material table as near trees.
    var base=vec3<f32>(0.0);
    switch hit.id {
        case 3u: { base=colors.wood.rgb; }
        case 12u: { base=colors.pine_wood.rgb; }
        case 7u: { base=colors.leaves.rgb; }
        case 18u: { base=colors.white_wood.rgb; }
        case 19u: { base=colors.white_leaves.rgb; }
        case 13u: { base=colors.cactus.rgb; }
        case 29u: { base=colors.birch_wood.rgb; }
        case 11u: { base=colors.birch_leaves.rgb; }
        case 32u: { base=colors.willow_leaves.rgb; }
        case 34u: { base=colors.willow_leaves_deep.rgb; }
        default: { base=colors.needles.rgb; }
    }
    var pbr=pbr_input_new();
    pbr.material.base_color=vec4<f32>(palette_color(base,hit.id,voxel_cell(world_hit,hit.normal)),1.0);
    pbr.material.flags |= STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
    pbr.world_position=vec4<f32>(world_hit,1.0);
    pbr.world_normal=hit.normal;
    pbr.N=hit.normal;
    pbr.is_orthographic=false;
    pbr.V=calculate_view(pbr.world_position,false);
    pbr.frag_coord=vec4<f32>(v.position.xy,clip.z/clip.w,1.0/clip.w);
    var out: FragmentOutput;
    out.color=main_pass_post_lighting_processing(pbr,apply_pbr_lighting(pbr));
    out.depth=clip.z/clip.w;
    return out;
#endif
}
