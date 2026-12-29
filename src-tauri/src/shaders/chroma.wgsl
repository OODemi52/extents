// Boundary search used by the V2 display controls.
fn oklab_to_srgb(lightness: f32, hue: vec2<f32>, chroma: f32) -> vec3<f32> {
  return lms_to_linear_srgb(oklab_to_lms(lightness, hue * chroma));
}

fn gamut_margin(rgb: vec3<f32>) -> f32 {
  return min(min(rgb.r, min(rgb.g, rgb.b)), 1.0 - max(rgb.r, max(rgb.g, rgb.b)));
}

// Locate the sRGB boundary along this pixel's hue at fixed Oklab lightness.
// Starting at neutral keeps the boundary estimate consistent across a gradient
// of the same hue and lightness. All sRGB colors have chroma below 0.4.
fn display_chroma_limit(lightness: f32, hue: vec2<f32>) -> f32 {
  var low = 0.0;
  var high = 0.4;
  var low_rgb = vec3<f32>(lightness * lightness * lightness);
  var high_rgb = oklab_to_srgb(lightness, hue, high);
  for (var i = 0u; i < 6u; i++) {
    let mid = (low + high) * 0.5;
    let mid_rgb = oklab_to_srgb(lightness, hue, mid);
    if (gamut_margin(mid_rgb) >= 0.0) {
      low = mid;
      low_rgb = mid_rgb;
    } else {
      high = mid;
      high_rgb = mid_rgb;
    }
  }
  // Interpolate each crossed RGB face separately where two limits meet.
  let one = vec3<f32>(1.0);
  let epsilon = vec3<f32>(1e-12);
  let upper = select(one, (one - low_rgb) / max(high_rgb - low_rgb, epsilon), high_rgb > one);
  let lower = select(one, low_rgb / max(low_rgb - high_rgb, epsilon), high_rgb < vec3<f32>(0.0));
  let face = min(upper, lower);
  let along = clamp(min(face.r, min(face.g, face.b)), 0.0, 1.0);
  return mix(low, high, along);
}

// Process version 2 applies these controls in display-linear sRGB.
fn legacy_display_chroma(rgb: vec3<f32>, saturation: f32, vibrance: f32) -> vec3<f32> {
  if ((saturation == 0.0 && vibrance == 0.0) || (rgb.r == rgb.g && rgb.g == rgb.b)) {
    return rgb;
  }
  let lab = srgb_to_oklab(rgb);
  let chroma = length(lab.yz);
  if (saturation == -1.0) {
    return vec3<f32>(lab.x * lab.x * lab.x);
  }
  if (chroma < 1e-6) {
    return rgb;
  }
  let hue = lab.yz / chroma;
  var gain = 1.0 + saturation;
  if (vibrance != 0.0 || saturation > 0.0) {
    var headroom = 0.0;
    if (gamut_margin(rgb) > 0.0) {
      headroom = max(display_chroma_limit(lab.x, hue) - chroma, 0.0);
    }
    let occupancy = chroma / (chroma + headroom);
    let muted = 1.0 - smoothstep(0.10, 0.90, occupancy);
    // Attenuate warm skin-like hues with a broad, continuous hue window.
    // Near-neutral and near-black colors have an unreliable chroma direction.
    let warm = smoothstep(0.574, 0.940, dot(hue, vec2<f32>(0.643, 0.766)));
    let confidence = smoothstep(0.10, 0.30, lab.x) * smoothstep(0.003, 0.018, chroma);
    gain *= exp2(vibrance * muted * (1.0 - 0.70 * warm) * confidence);
    if (gain == 1.0 || (gain > 1.0 && headroom == 0.0)) {
      return rgb;
    }
    let increase = chroma * (gain - 1.0);
    if (increase > 0.5 * headroom) {
      // A slope-matched shoulder approaches the boundary without flattening
      // distinct vivid colors onto the same maximum chroma.
      let limited = headroom * (1.0 - 0.25 * headroom / increase);
      gain = 1.0 + limited / chroma;
    }
  }
  // At the concave blue tip even a small chroma reduction can cross the red
  // plane very slightly. Clamp the final linear signal to the display cube.
  return clamp(oklab_to_srgb(lab.x, hue, chroma * gain), vec3<f32>(0.0), vec3<f32>(1.0));
}
