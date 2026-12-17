// Tracers, muzzle flashes and shell bursts: camera-facing streaks between two points, all in one draw call.
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;

struct Spark {
    from_width: vec4<f32>,
    to_kind: vec4<f32>, // w: 0 team A tracer, 1 team B tracer, 2 and up burst with fade in the fraction
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<storage, read> sparks: array<Spark>;

struct Varying {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) color: vec3<f32>,
    @location(2) @interpolate(flat) round: f32,
};

@vertex
fn vertex(@location(0) position: vec3<f32>) -> Varying {
    let s = sparks[u32(position.z)];
    let a = s.from_width.xyz;
    let b = s.to_kind.xyz;
    let width = s.from_width.w;
    let centre = mix(a, b, position.y + 0.5);
    let to_camera = view.world_position.xyz - centre;
    var along = b - a;
    var up = vec3(0.0);
    if dot(along, along) < 0.01 {
        along = vec3(0.0, 1.0, 0.0);
        up = along * position.y * width;
    }
    let side = normalize(cross(along, to_camera));
    // Never thinner than about a pixel, so distant tracers do not flicker.
    let wide = select(width, max(width, length(to_camera) * 0.0012), width > 0.0);

    var out: Varying;
    out.clip = position_world_to_clip(centre + up + side * position.x * wide);
    out.at = position.xy * 2.0;
    let kind = s.to_kind.w;
    out.round = step(2.0, kind);
    if kind >= 2.0 {
        out.color = vec3(6.0, 2.6, 0.8) * (1.0 - fract(kind));
    } else {
        out.color = select(vec3(4.0, 1.6, 0.4), vec3(0.6, 2.4, 4.0), kind > 0.5);
    }
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    var glow = saturate(1.0 - in.at.x * in.at.x * 0.5) * saturate(1.2 - abs(in.at.y));
    if in.round > 0.5 {
        glow = pow(saturate(1.0 - length(in.at)), 1.5);
    }
    return vec4(in.color * glow, glow);
}
