@group(0) @binding(0) var display_image: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> counts: array<atomic<u32>>;

override density_edge: u32;
override sample_edge: u32;
@group(0) @binding(2) var<uniform> scope_kind: u32;
const WAVEFORM = 1u;
const VECTORSCOPE = 2u;
const CIE_XY = 3u;

// Full-range sRGB output codes use the same transfer function as the PNG readback.
fn encode_srgb(value: vec3<f32>) -> vec3<f32> {
  let c = clamp(value, vec3<f32>(0.0), vec3<f32>(1.0));
  return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3<f32>(0.0031308));
}

fn visible_finite(p: vec4<f32>) -> bool {
  let exponent = bitcast<vec4<u32>>(p) & vec4<u32>(0x7f800000u);
  return p.a > 0.0 && all(exponent != vec4<u32>(0x7f800000u));
}

// Nearest 8-bit code and nearest BT.709 luma of those codes. Integer luma
// gives a reproducible upward tie at half a code, including on fused-math GPUs.
fn code_levels(linear: vec3<f32>) -> vec4<u32> {
  let rgb = vec3<u32>(floor(encode_srgb(linear) * 255.0 + 0.5));
  let luma = (2126u * rgb.r + 7152u * rgb.g + 722u * rgb.b + 5000u) / 10000u;
  return vec4<u32>(rgb, luma);
}

var<workgroup> local_histogram: array<atomic<u32>, 1024>;

// Each 16×16 workgroup reduces a 64×64 source tile in shared memory.
// Workgroup memory starts at zero. Only populated bins reach the global histogram.
@compute @workgroup_size(16, 16)
fn histogram(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) id: vec3<u32>,
             @builtin(local_invocation_index) lane: u32) {
  let size = textureDimensions(display_image);
  let origin = group.xy * 64u + id.xy;
  for (var y = origin.y; y < min(size.y, (group.y + 1u) * 64u); y += 16u) {
    for (var x = origin.x; x < min(size.x, (group.x + 1u) * 64u); x += 16u) {
      let p = textureLoad(display_image, vec2<i32>(i32(x), i32(y)), 0);
      if (visible_finite(p)) {
        let levels = code_levels(p.rgb);
        atomicAdd(&local_histogram[levels.r], 1u);
        atomicAdd(&local_histogram[256u + levels.g], 1u);
        atomicAdd(&local_histogram[512u + levels.b], 1u);
        atomicAdd(&local_histogram[768u + levels.a], 1u);
      }
    }
  }
  workgroupBarrier();
  for (var bin = lane; bin < 1024u; bin += 256u) {
    let count = atomicLoad(&local_histogram[bin]);
    if (count > 0u) {
      atomicAdd(&counts[bin], count);
    }
  }
}

fn density_bin(point: vec2<f32>) -> u32 {
  let p = min(vec2<u32>(clamp(point, vec2<f32>(0.0), vec2<f32>(1.0)) * f32(density_edge)), vec2<u32>(density_edge - 1u));
  return p.y * density_edge + p.x;
}

@compute @workgroup_size(8, 8)
fn density(@builtin(global_invocation_id) id: vec3<u32>) {
  let size = textureDimensions(display_image);
  let grid = min(size, vec2<u32>(sample_edge));
  if (any(id.xy >= grid)) { return; }
  let pixel = ((2u * id.xy + vec2<u32>(1u)) * size) / (2u * grid);
  let p = textureLoad(display_image, vec2<i32>(pixel), 0);
  if (!visible_finite(p)) { return; }
  let rgb = clamp(p.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
  if (scope_kind == WAVEFORM) {
    let levels = (code_levels(rgb) * density_edge) / 256u;
    let x = ((2u * pixel.x + 1u) * density_edge) / (2u * size.x);
    let plane = density_edge * density_edge;
    atomicAdd(&counts[levels.r * density_edge + x], 1u);
    atomicAdd(&counts[plane + levels.g * density_edge + x], 1u);
    atomicAdd(&counts[2u * plane + levels.b * density_edge + x], 1u);
    atomicAdd(&counts[3u * plane + levels.a * density_edge + x], 1u);
    return;
  }
  if (scope_kind == VECTORSCOPE) {
    let code = encode_srgb(rgb);
    let y = code.g + 0.2126 * (code.r - code.g) + 0.0722 * (code.b - code.g);
    // Full-range BT.709 Cb is horizontal and Cr is vertical, each spanning −0.5..0.5.
    let cb_cr = (code.br - vec2<f32>(y)) / vec2<f32>(1.8556, 1.5748);
    atomicAdd(&counts[density_bin(cb_cr + vec2<f32>(0.5))], 1u);
    return;
  }
  // sRGB primaries and D65 white, with the CIE 1931 2° observer.
  let xyz = mat3x3<f32>(
    vec3<f32>(0.41239080, 0.21263901, 0.01933082),
    vec3<f32>(0.35758434, 0.71516868, 0.11919478),
    vec3<f32>(0.18048079, 0.07219232, 0.95053215)
  ) * rgb;
  if (all(rgb == vec3<f32>(0.0))) { return; }
  if (scope_kind == CIE_XY) {
    let xy = xyz.xy / (xyz.x + xyz.y + xyz.z);
    atomicAdd(&counts[density_bin(xy / vec2<f32>(0.8, 0.9))], 1u);
  } else {
    let uv = vec2<f32>(4.0 * xyz.x, 9.0 * xyz.y) / (xyz.x + 15.0 * xyz.y + 3.0 * xyz.z);
    atomicAdd(&counts[density_bin(uv / 0.65)], 1u);
  }
}
