// Scalar self-guided filter in log2 luminance (stops).
// Independent implementation of the guided-filter equations; see tonal-controls.md.
struct GuideParameters { factor: u32, radius: u32, unused0: u32, unused1: u32 };
@group(0) @binding(0) var input_image: texture_2d<f32>;
@group(0) @binding(1) var result_image: texture_storage_2d<rg32float, write>;
@group(0) @binding(2) var<uniform> settings: GuideParameters;

fn in_bounds(p: vec2<u32>) -> bool { return all(p < textureDimensions(result_image)); }

@compute @workgroup_size(16, 16)
fn pack(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (!in_bounds(gid.xy)) { return; }
  let size = textureDimensions(input_image);
  let origin = gid.xy * settings.factor;
  var total = 0.0;
  var weight = 0.0;
  for (var y = 0u; y < settings.factor; y++) {
    for (var x = 0u; x < settings.factor; x++) {
      let p = origin + vec2<u32>(x,y);
      if (all(p < size)) {
        let rgba = textureLoad(input_image, vec2<i32>(p), 0);
        let alpha = clamp(rgba.a, 0.0, 1.0);
        let luminance = dot(rgba.rgb, vec3<f32>(0.2627,0.6780,0.0593));
        total += log2(max(luminance, exp2(-24.0))) * alpha;
        weight += alpha;
      }
    }
  }
  var value = -24.0;
  if (weight > 0.0) { value = total / weight; }
  textureStore(result_image, vec2<i32>(gid.xy), vec4<f32>(value, value*value, 0.0, 0.0));
}

fn mean_at(p: vec2<i32>, direction: vec2<i32>) -> vec2<f32> {
  let size = vec2<i32>(textureDimensions(input_image));
  var sum = vec2<f32>(0.0);
  var count = 0.0;
  for (var i = -i32(settings.radius); i <= i32(settings.radius); i++) {
    let q = p + direction*i;
    if (all(q >= vec2<i32>(0)) && all(q < size)) {
      sum += textureLoad(input_image, q, 0).rg;
      count += 1.0;
    }
  }
  return sum / max(count, 1.0);
}

@compute @workgroup_size(16, 16)
fn horizontal(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (!in_bounds(gid.xy)) { return; }
  let p = vec2<i32>(gid.xy);
  textureStore(result_image, p, vec4<f32>(mean_at(p,vec2<i32>(1,0)),0.0,0.0));
}

@compute @workgroup_size(16, 16)
fn vertical(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (!in_bounds(gid.xy)) { return; }
  let p = vec2<i32>(gid.xy);
  textureStore(result_image, p, vec4<f32>(mean_at(p,vec2<i32>(0,1)),0.0,0.0));
}

@compute @workgroup_size(16, 16)
fn coefficients(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (!in_bounds(gid.xy)) { return; }
  let p = vec2<i32>(gid.xy);
  let moments = textureLoad(input_image,p,0).rg;
  let variance = max(moments.y - moments.x*moments.x, 0.0);
  let a = variance / (variance + 0.04);
  textureStore(result_image,p,vec4<f32>(a, (1.0-a)*moments.x,0.0,0.0));
}
