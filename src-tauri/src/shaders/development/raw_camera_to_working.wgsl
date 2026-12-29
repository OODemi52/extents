
fn camera_to_working_space(camera_color: vec3<f32>) -> vec3<f32> {
  return vec3<f32>(
    dot(development_parameters.camera_to_working_red.xyz, camera_color),
    dot(development_parameters.camera_to_working_green.xyz, camera_color),
    dot(development_parameters.camera_to_working_blue.xyz, camera_color)
  );
}

// Reconstruct only clipped camera channels, after WB puts neutral readings on
// a common scale. A clipped value is a lower bound. Its unclipped neighbors in
// color space are measured anchors. The harmonic mean gives the weaker anchor
// more weight on strongly colored lights. If every channel clips, all three
// approach the strongest measured WB signal. No missing texture is inferred.
fn recover_clipped_channels(rgb: vec3<f32>, clipping: vec3<f32>) -> vec3<f32> {
  let first = max(rgb.yzx, clipping.yzx * rgb.zxy);
  let second = max(rgb.zxy, clipping.zxy * rgb.yzx);
  let lo = min(first, second);
  let hi = max(first, second);
  let estimate = lo / (0.5 + 0.5 * lo / max(hi, vec3<f32>(0.000001)));
  return rgb + clipping * max(estimate - rgb, vec3<f32>(0.0));
}

@compute @workgroup_size(16, 16)
fn cs_main(@builtin(global_invocation_id) global_id: vec3<u32>) {
  let output_size = textureDimensions(output_texture);

  if (global_id.x >= output_size.x || global_id.y >= output_size.y) {
    return;
  }

  let pixel = vec2<i32>(i32(global_id.x), i32(global_id.y));
  let sample = textureLoad(source_texture, pixel, 0);
  var white_balanced_camera_color = sample.rgb * development_parameters.white_balance.xyz;
  if (development_parameters.process_version >= 3u && sample.a > 0.0) {
    let clipping = unpack4x8unorm(u32(sample.a)).rgb;
    white_balanced_camera_color = recover_clipped_channels(white_balanced_camera_color, clipping);
  }
  var working_color = camera_to_working_space(white_balanced_camera_color);
  if (development_parameters.process_version < 3u) {
    working_color = max(working_color, vec3<f32>(0.0));
  }

  textureStore(output_texture, pixel, vec4<f32>(working_color, 1.0));
}
