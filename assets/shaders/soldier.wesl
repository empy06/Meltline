// Infantry billboards. Each quad reads its soldier from a storage buffer, so one shader serves both drawing paths:
//   custom:    one big mesh, the soldier index is stored in position.z and the mesh tag is 0
//   automatic: one entity per soldier sharing a unit quad, the index comes from the mesh tag
import bevy_pbr::render::mesh_functions::get_tag;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;

// xyz: feet position as float bits. w: facing (8 bits), pose row (4), team (1), visible (1).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<storage, read> soldiers: array<vec4<u32>>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var atlas_sampler: sampler;

const TAU: f32 = 6.2831853;
const SPAN: f32 = 2.4;
const FEET: f32 = 0.2;

struct Corner {
    @builtin(instance_index) instance: u32,
    @location(0) position: vec3<f32>,
};

struct Varying {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) team: u32,
};

@vertex
fn vertex(in: Corner) -> Varying {
    let s = soldiers[u32(in.position.z) + get_tag(in.instance)];
    let feet = bitcast<vec3<f32>>(s.xyz);
    let visible = f32((s.w >> 13u) & 1u);
    let to_camera = view.world_position.xyz - feet;
    let flat_dir = normalize(vec3(to_camera.x, 0.0, to_camera.z) + vec3(1e-4, 0.0, 0.0));
    let right = vec3(flat_dir.z, 0.0, -flat_dir.x);

    let offset = right * in.position.x * SPAN + vec3(0.0, (in.position.y + 0.5) * SPAN - FEET, 0.0);

    // Which of the eight pre-rendered sides faces the camera.
    let facing = f32(s.w & 255u) / 256.0 * TAU;
    let camera = atan2(-flat_dir.z, flat_dir.x);
    let turn = (facing - camera) / TAU * 8.0;
    let column = u32(i32(round(turn)) + 32) % 8u;
    let row = (s.w >> 8u) & 15u;

    var out: Varying;
    out.clip = position_world_to_clip(feet + offset * visible);
    out.uv = (vec2(f32(column), f32(row)) + vec2(in.position.x + 0.5, 0.5 - in.position.y)) / 8.0;
    out.team = (s.w >> 12u) & 1u;
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let texel = textureSample(atlas, atlas_sampler, in.uv);
    if texel.a < 0.5 {
        discard;
    }
    let tint = select(vec3(0.80, 0.22, 0.12), vec3(0.16, 0.36, 0.80), in.team == 1u);
    return vec4(texel.rgb * tint, 1.0);
}
