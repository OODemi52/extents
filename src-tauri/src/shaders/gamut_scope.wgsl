struct ScopePair {
  adjusted: vec4<f32>,
  displayed: vec4<f32>,
};

override grid_edge: u32;
@group(0) @binding(0) var adjusted_image: texture_2d<f32>;
@group(0) @binding(1) var display_image: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> samples: array<ScopePair>;

@compute @workgroup_size(8, 8)
fn sample_gamut(@builtin(global_invocation_id) id: vec3<u32>) {
  let size = textureDimensions(adjusted_image);
  let grid = min(size, vec2<u32>(grid_edge));
  if (any(id.xy >= grid)) {
    return;
  }
  // Both checkpoints use the original texel at the center of each grid cell.
  let pixel = vec2<i32>(((2u * id.xy + vec2<u32>(1u)) * size) / (2u * grid));
  let adjusted = textureLoad(adjusted_image, pixel, 0);
  let index = id.y * grid.x + id.x;
  samples[index].adjusted = vec4<f32>(working_to_display_rgb(adjusted.rgb), adjusted.a);
  samples[index].displayed = textureLoad(display_image, pixel, 0);
}
