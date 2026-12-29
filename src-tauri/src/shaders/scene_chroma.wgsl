// Linear Rec.2020 (D65) to Oklab's LMS, and its inverse. These combine
// the Rec.2020 primary transform with Ottosson's linear-sRGB to LMS matrix.
fn working_to_oklab(rgb: vec3<f32>) -> vec3<f32> {
  let lms = vec3<f32>(
    dot(rgb, vec3<f32>(0.6167557872, 0.3601983994, 0.0230458134)),
    dot(rgb, vec3<f32>(0.2651330640, 0.6358393641, 0.0990275718)),
    dot(rgb, vec3<f32>(0.1001026342, 0.2039065194, 0.6959908464))
  );
  return oklab_from_roots(sign(lms) * pow(abs(lms), vec3<f32>(1.0 / 3.0)));
}

fn oklab_to_working(lightness: f32, ab: vec2<f32>) -> vec3<f32> {
  let lms = oklab_to_lms(lightness, ab);
  return vec3<f32>(
    dot(lms, vec3<f32>(2.1399067357, -1.2463895088, 0.1064827730)),
    dot(lms, vec3<f32>(-0.8847358625, 2.1632309821, -0.2784951194)),
    dot(lms, vec3<f32>(-0.0485737580, -0.4545031429, 1.5030769009))
  );
}

fn scene_chroma(rgb: vec3<f32>, saturation: f32, vibrance: f32) -> vec3<f32> {
  if ((saturation == 0.0 && vibrance == 0.0) || all(rgb == rgb.ggg)) {
    return rgb;
  }
  // Editing the channel ratios makes a color respond consistently across
  // exposure changes. Restore its original intensity before writing the pixel.
  let scale = max(abs(rgb.r), max(abs(rgb.g), abs(rgb.b)));
  let lab = working_to_oklab(rgb / scale);
  if (saturation == -1.0) {
    return vec3<f32>(lab.x * lab.x * lab.x * scale);
  }
  let chroma = length(lab.yz);
  if (chroma < 1e-6) {
    return rgb;
  }
  let relative_chroma = chroma / max(abs(lab.x), 1e-6);
  let vivid = smoothstep(0.03, 0.40, relative_chroma);
  var gain = (1.0 + saturation) * (1.0 - 0.12 * saturation);
  if (saturation > 0.0) {
    gain = 1.0 + saturation * (0.90 + 0.32 * vivid);
  }
  if (vibrance < 0.0) {
    gain *= mix(0.06 + 0.27 * vivid, 1.0, pow(1.0 + vibrance, 1.32));
  } else if (vibrance > 0.0) {
    let hue = lab.yz / chroma;
    let warm = smoothstep(0.574, 0.940, dot(hue, vec2<f32>(0.643, 0.766)));
    let confidence = smoothstep(0.003, 0.035, relative_chroma);
    let selectivity = (1.0 - 0.55 * warm) / (1.0 + 2.8 * vivid);
    gain *= 1.0 + vibrance * (0.55 + 1.30 * vibrance) * selectivity * confidence;
  }
  return oklab_to_working(lab.x, lab.yz * gain) * scale;
}
