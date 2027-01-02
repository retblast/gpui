struct Projection {
    viewport: vec2<f32>,
    viewport_origin: vec2<f32>,
    origin: vec2<f32>,
    source_origin: vec2<f32>,
    source_size: vec2<f32>,
    target_size: vec2<f32>,
    angles: vec2<f32>,
    distance_and_depth: vec2<f32>,
    blur: f32,
    mask_radius: f32,
    mask_enabled: u32,
    pad0: u32,
    mask_bounds: vec4<f32>,
}

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0) var<uniform> geometry: Projection;
@group(0) @binding(1) var layer: texture_2d<f32>;
@group(0) @binding(2) var layer_sampler: sampler;

@vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let corner = array(vec2(0., 0.), vec2(1., 0.), vec2(0., 1.), vec2(1., 1.))[index];
    let sample_px = geometry.source_origin + corner * geometry.source_size;
    let p = sample_px - geometry.origin;
    let s = sin(geometry.angles);
    let c = cos(geometry.angles);
    let z = s.x * p.y - c.x * s.y * p.x - geometry.distance_and_depth.y;
    let w = 1.0 - z / geometry.distance_and_depth.x;
    let camera = vec2(c.y * p.x, c.x * p.y + s.x * s.y * p.x);
    let screen = camera + w * (geometry.origin - geometry.viewport_origin);
    let clip = screen / geometry.viewport * vec2(2., -2.) + vec2(-w, w);
    return Vertex(vec4(clip, 0., w), corner);
}

// Sample the layer with a bounded blur. The layer holds premultiplied
// colours, so averaging the samples keeps that alpha correct.
// Five bilinear-offset taps (centre plus the four diagonals) approximate
// the former 5x5 tent kernel at one fifth of the texture fetches; the
// sampler's own filtering supplies the cross-axis smoothing.
fn sample_blurred(uv: vec2<f32>) -> vec4<f32> {
    let tex_scale = geometry.source_size / geometry.target_size;
    let max_uv = max(tex_scale - vec2<f32>(0.5) / geometry.target_size, vec2<f32>(0.0));
    let tex_uv = clamp(uv * tex_scale, vec2<f32>(0.0), max_uv);
    if (geometry.blur <= 0.0) {
        return textureSampleLevel(layer, layer_sampler, tex_uv, 0.0);
    }
    let step = vec2<f32>(geometry.blur * 0.5) / geometry.target_size;
    var total = textureSampleLevel(layer, layer_sampler, tex_uv, 0.0) * 0.5;
    for (var sign = -1; sign <= 1; sign = sign + 2) {
        let offset = vec2<f32>(f32(sign), f32(sign)) * step;
        let offset_alt = vec2<f32>(f32(sign), -f32(sign)) * step;
        total = total + textureSampleLevel(layer, layer_sampler, clamp(tex_uv + offset, vec2<f32>(0.0), max_uv), 0.0) * 0.125;
        total = total + textureSampleLevel(layer, layer_sampler, clamp(tex_uv + offset_alt, vec2<f32>(0.0), max_uv), 0.0) * 0.125;
    }
    return total;
}

// Coverage of one rounded face, in source pixels.
fn mask_coverage(uv: vec2<f32>) -> f32 {
    let point = uv * geometry.source_size;
    let lower = geometry.mask_bounds.xy;
    let upper = geometry.mask_bounds.zw;
    let center = (lower + upper) * 0.5;
    let half = max((upper - lower) * 0.5, vec2<f32>(0.0));
    let radius = min(max(geometry.mask_radius, 0.0), min(half.x, half.y));
    let q = abs(point - center) - half + vec2<f32>(radius);
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    return 1.0 - smoothstep(-0.5, 0.5, distance);
}

@fragment fn fragment(input: Vertex) -> @location(0) vec4<f32> {
    var color = sample_blurred(input.uv);
    if (geometry.mask_enabled != 0u) {
        let coverage = mask_coverage(input.uv);
        color = vec4<f32>(color.rgb * coverage, color.a * coverage);
    }
    return color;
}
