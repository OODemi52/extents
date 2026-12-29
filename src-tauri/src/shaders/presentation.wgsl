// ---------- Vertex Structures ----------
struct VertexInput {
  @location(0) position: vec3<f32>,
  @location(1) texture_coordinates: vec2<f32>,
};

struct VertexOutput {
  @builtin(position) clip_position: vec4<f32>,
  @location(0) texture_coordinates: vec2<f32>,
};

// ---------- Uniforms ----------
struct Transform {
  scale: vec2<f32>,
  offset: vec2<f32>,
  display_checkerboard: vec2<f32>,
  clipping: vec2<u32>,
};

@group(0) @binding(2)
var<uniform> uTransform: Transform;

// ---------- Texture Bindings ----------
@group(0) @binding(0)
var imageTexture: texture_2d<f32>;

// ---------- Sampler Bindings ----------
@group(0) @binding(1)
var imageSampler: sampler;

// ---------- Constants ----------
const CHECKERBOARD_TILE_SIZE: f32 = 4.0;
const CHECKERBOARD_DARK_TILE: vec3<f32> = vec3<f32>(0.50, 0.50, 0.50);
const CHECKERBOARD_LIGHT_TILE: vec3<f32> = vec3<f32>(0.85, 0.85, 0.85);

// ---------- Vertex Shader ----------
@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
  var output: VertexOutput;

  let transformed = model.position.xy * uTransform.scale + uTransform.offset;

  output.clip_position = vec4<f32>(transformed, model.position.z, 1.0);
  output.texture_coordinates = model.texture_coordinates;

  return output;
}

// ---------- Checkerboard ----------
fn checkerboard_tile_color(texture_element: vec2<f32>) -> vec3<f32> {
  let checkerboard = vec2<u32>(floor((texture_element * uTransform.scale) / CHECKERBOARD_TILE_SIZE));
  let is_dark_tile = ((checkerboard.x + checkerboard.y) % 2u) == 0u;

  return select(CHECKERBOARD_LIGHT_TILE, CHECKERBOARD_DARK_TILE, is_dark_tile);
}

// Half-code boundaries for the histogram's rounded 8-bit sRGB values, in linear light.
fn clipping_color(color: vec3<f32>, source: vec4<f32>, clipping: vec2<u32>, position: vec2<f32>) -> vec3<f32> {
  let exponent = bitcast<vec4<u32>>(source) & vec4<u32>(0x7f800000u);
  if (source.a <= 0.0 || any(exponent == vec4<u32>(0x7f800000u))) { return color; }
  let shadow = clipping.x != 0u && any(source.rgb < vec3<f32>(0.00015176349));
  let highlight = clipping.y != 0u && any(source.rgb >= vec3<f32>(0.99554525));
  // A saturated primary can reach both endpoints in different channels of the same pixel.
  let stripe = (u32(position.x + position.y) / 4u) % 2u;
  if (highlight && (!shadow || stripe == 0u)) { return vec3<f32>(1.0, 0.015, 0.015); }
  if (shadow) { return vec3<f32>(0.015, 0.09, 1.0); }
  return color;
}

// ---------- Fragment Shader ----------
@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
  let texture_sample = textureSample(imageTexture, imageSampler, input.texture_coordinates);
  let texture_size = vec2<f32>(textureDimensions(imageTexture, 0));
  let texture_element = input.texture_coordinates * texture_size;
  var display_color = texture_sample.rgb;
  if (any(uTransform.clipping != vec2<u32>(0u))) {
    let texel = clamp(vec2<i32>(texture_element), vec2<i32>(0), vec2<i32>(texture_size) - 1);
    display_color = clipping_color(display_color, textureLoad(imageTexture, texel, 0), uTransform.clipping, input.clip_position.xy);
  }
  let tile_checker = checkerboard_tile_color(texture_element);

  if (uTransform.display_checkerboard.x < 0.5) {
    return vec4<f32>(display_color, 1.0);
  }

  let rgb_values = tile_checker * (1.0 - texture_sample.a) + display_color * texture_sample.a;

  return vec4<f32>(rgb_values, 1.0);
}
