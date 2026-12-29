// Björn Ottosson's published D65 Oklab matrices, available in the public domain.
// https://bottosson.github.io/posts/oklab/
fn srgb_to_oklab(rgb: vec3<f32>) -> vec3<f32> {
  let lms = vec3<f32>(
    dot(rgb, vec3<f32>(0.4122214708, 0.5363325363, 0.0514459929)),
    dot(rgb, vec3<f32>(0.2119034982, 0.6806995451, 0.1073969566)),
    dot(rgb, vec3<f32>(0.0883024619, 0.2817188376, 0.6299787005))
  );
  let roots = sign(lms) * pow(abs(lms), vec3<f32>(1.0 / 3.0));
  return oklab_from_roots(roots);
}

fn lms_to_linear_srgb(lms: vec3<f32>) -> vec3<f32> {
  return vec3<f32>(
    dot(lms, vec3<f32>(4.0767416621, -3.3077115913, 0.2309699292)),
    dot(lms, vec3<f32>(-1.2684380046, 2.6097574011, -0.3413193965)),
    dot(lms, vec3<f32>(-0.0041960863, -0.7034186147, 1.7076147010))
  );
}

// D65 Rec.2020 to D65 sRGB. Differences from green keep exact grays achromatic.
fn working_to_display_rgb(color: vec3<f32>) -> vec3<f32> {
  return color.ggg +
    (color.r - color.g) * vec3<f32>(1.6604910021, -0.1245504745, -0.0181507634) +
    (color.b - color.g) * vec3<f32>(-0.0728498633, -0.0083494226, 1.1187296614);
}

// The ratios L/M, M/S and S/L of a positive mixture of sRGB primaries lie
// between the ratios of the primaries themselves. Taking cube roots preserves
// those inequalities. In Oklab the six resulting bounds are planes, so a
// line from neutral crosses their common boundary at most once.
fn fit_cone_ratios(lightness: f32, offsets: vec3<f32>) -> f32 {
  // Extrema over the three primaries of cbrt(row_i / row_j) in srgb_to_oklab.
  let minimum = vec3<f32>(0.782443871, 0.554483596, 0.598339124);
  let maximum = vec3<f32>(1.248334081, 1.341878489, 2.304931930);
  let lower = (minimum * offsets.yzx - offsets) / (1.0 - minimum);
  let upper = (offsets - maximum * offsets.yzx) / (maximum - 1.0);
  let limits = max(lower, upper);
  return lightness / max(lightness, max(limits.r, max(limits.g, limits.b)));
}

// The RAW view fits only the primaries, preserving light above display white
// for the tone curve. Direct SDR fits the white boundary as well.
fn fit_display_primaries(rgb: vec3<f32>, direct_sdr: bool) -> vec3<f32> {
  if (all(rgb >= vec3<f32>(0.0)) && (!direct_sdr || all(rgb <= vec3<f32>(1.0)))) {
    return rgb;
  }
  let scale = max(abs(rgb.r), max(abs(rgb.g), abs(rgb.b)));
  let lab = srgb_to_oklab(rgb / scale);
  let lightness = lab.x;
  if (lightness <= 0.0) {
    return vec3<f32>(0.0);
  }
  let neutral = lightness * lightness * lightness;
  let white = 1.0 / max(scale, 1e-30);
  let offsets = oklab_chroma_roots(lab.yz);
  var fraction = fit_cone_ratios(lightness, offsets);
  if (direct_sdr) {
    if (neutral >= white) {
      return vec3<f32>(1.0);
    }
    // Every cone response of bounded sRGB is at most that of white.
    let peak_offset = max(offsets.x, max(offsets.y, offsets.z));
    let headroom = pow(white, 1.0 / 3.0) - lightness;
    if (peak_offset > headroom) {
      fraction = min(fraction, max(headroom, 0.0) / max(peak_offset, 1e-30));
    }
  }
  let roots = vec3<f32>(lightness) + fraction * offsets;
  let color = lms_to_linear_srgb(roots * roots * roots);

  // The planes enclose the curved gamut. Fit the remaining distance along
  // a straight RGB line to the same neutral, allowing hue to bend at the edge.
  let low = min(color.r, min(color.g, color.b));
  let high = max(color.r, max(color.g, color.b));
  var rgb_fraction = 1.0;
  if (low < 0.0) {
    rgb_fraction = neutral / (neutral - low);
  }
  if (direct_sdr && high > white) {
    rgb_fraction = min(rgb_fraction, (white - neutral) / (high - neutral));
  }
  let fitted = max(vec3<f32>(0.0), vec3<f32>(neutral) + rgb_fraction * (color - neutral)) * scale;
  if (direct_sdr) {
    return min(fitted, vec3<f32>(1.0));
  }
  return fitted;
}
