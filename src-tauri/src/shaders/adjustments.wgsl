struct AdjustmentParameters {
  exposure: vec4<f32>,
  tones: vec4<f32>,
  chroma: vec4<f32>,
};

@group(0) @binding(0)
var source_texture: texture_2d<f32>;

@group(0) @binding(1)
var output_texture: texture_storage_2d<rgba32float, write>;

@group(0) @binding(2)
var<uniform> adjustment_parameters: AdjustmentParameters;

@group(0) @binding(3) var guide_coefficients: texture_2d<f32>;

const MIDDLE_GRAY: f32 = 0.18;

fn guide_at(pixel: vec2<i32>, source_size: vec2<u32>) -> vec2<f32> {
  let size = vec2<i32>(textureDimensions(guide_coefficients));
  let factor = max(1.0, ceil(f32(max(source_size.x, source_size.y)) / 1024.0));
  let p = (vec2<f32>(pixel) + vec2<f32>(0.5)) / factor - vec2<f32>(0.5);
  let lo = vec2<i32>(floor(p));
  let f = fract(p);
  let limit = size-vec2<i32>(1);
  let a = textureLoad(guide_coefficients,clamp(lo,vec2<i32>(0),limit),0).rg;
  let b = textureLoad(guide_coefficients,clamp(lo+vec2<i32>(1,0),vec2<i32>(0),limit),0).rg;
  let c = textureLoad(guide_coefficients,clamp(lo+vec2<i32>(0,1),vec2<i32>(0),limit),0).rg;
  let d = textureLoad(guide_coefficients,clamp(lo+vec2<i32>(1,1),vec2<i32>(0),limit),0).rg;
  return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
}

// A monotone analytic global curve. Derivatives of the white tail and black
// endpoint remain positive throughout the documented [-100,100] controls.
fn global_luminance(value: f32) -> f32 {
  let controls = adjustment_parameters.tones.xyz;
  var y = value;
  if (controls.x != 0.0 && y > 0.0) {
    let slope = exp2(0.75*controls.x);
    y = MIDDLE_GRAY * exp2(clamp(log2(y/MIDDLE_GRAY)*slope,-120.0,120.0));
  }
  if (controls.y != 0.0) {
    let white_gain = exp2(2.0*controls.y);
    y *= 1.0 + (white_gain-1.0)*(y/(y+4.0*MIDDLE_GRAY));
  }
  if (controls.z != 0.0) {
    let knee = MIDDLE_GRAY/4.0;
    y = max(0.0, y + (MIDDLE_GRAY/8.0)*controls.z*knee/(y+knee));
  }
  return y;
}

fn apply_exposure(color: vec3<f32>, exposure_ev: f32) -> vec3<f32> {
  return color * exp2(exposure_ev);
}

// All v3 gains are exposure offsets in stops. The contrast function changes
// the slope around middle gray and tends back to zero offset in both tails.
fn global_tone_ev(zone: f32, controls: vec3<f32>) -> f32 {
  let distance = zone / 2.5;
  let contrast_ev = 0.75 * controls.x * zone / (1.0 + distance * distance);
  let contrasted_zone = zone + contrast_ev;
  let white_weight = smoothstep(0.5, 4.75, contrasted_zone);
  var black_weight = 1.0 - smoothstep(-5.0, -1.0, contrasted_zone);
  if (controls.z > 0.0) {
    // Keep half the incoming stop spacing even at Blacks +100. The lift
    // remains one stop at zone -3 and has a flat tangent at both ends.
    let x = clamp((contrasted_zone + 3.0) / 2.5, -1.0, 1.0);
    let x2 = x * x;
    black_weight = 0.5 - x * (0.625 - 0.125 * x2 * x2);
  }
  return contrast_ev + 2.0 * (controls.y * white_weight + controls.z * black_weight);
}

fn guided_tone_ev(zone: f32, highlights: f32, shadows: f32) -> f32 {
  let shadow_weight = 1.0 - smoothstep(-4.5, 0.5, zone);
  // Give the brightest specular signals room above the textured highlights.
  let highlight_weight = smoothstep(0.0, 3.5, zone) * (1.0 - smoothstep(3.5, 7.75, zone));
  return 2.6 * shadows * shadow_weight + 2.0 * highlights * highlight_weight;
}

fn scale_scene_color(color: vec3<f32>, gain_ev: f32) -> vec3<f32> {
  let peak = max(abs(color.r), max(abs(color.g), abs(color.b)));
  if (gain_ev == 0.0 || peak <= 0.0) {
    return color;
  }
  if (abs(gain_ev) <= 32.0 && peak < exp2(88.0)) {
    return apply_exposure(color, gain_ev);
  }
  // The recipe also admits extreme exposures. Scale the peak in log space
  // and leave exponent headroom for chroma and the output matrix.
  return (color / peak) * exp2(min(log2(peak) + gain_ev, 120.0));
}

fn photographic_adjustments(color: vec3<f32>, pixel: vec2<i32>, size: vec2<u32>) -> vec3<f32> {
  let exposure = adjustment_parameters.exposure;
  let controls = adjustment_parameters.tones.xyz;
  let use_guide = exposure.z != 0.0 || exposure.w != 0.0;
  let use_global = any(controls != vec3<f32>(0.0));
  var gain_ev = exposure.x + exposure.y;
  if (use_guide || use_global) {
    let luminance = dot(color, vec3<f32>(0.2627, 0.6780, 0.0593));
    if (luminance > 0.0) {
      let log_luminance = log2(luminance);
      let reference = exposure.x + exposure.y - log2(MIDDLE_GRAY);
      var guided_ev = 0.0;
      if (use_guide) {
        let ab = guide_at(pixel, size);
        // Use the same -24 stop noise floor as the guide analysis.
        let guide_zone = ab.x * max(log_luminance, -24.0) + ab.y + reference;
        guided_ev = guided_tone_ev(guide_zone, exposure.z, exposure.w);
        gain_ev += guided_ev;
      }
      if (use_global) {
        gain_ev += global_tone_ev(log_luminance + reference + guided_ev, controls);
      }
    }
  }
  return scale_scene_color(color, gain_ev);
}

@compute @workgroup_size(16, 16)
fn cs_main(@builtin(global_invocation_id) global_id: vec3<u32>) {
  let output_size = textureDimensions(output_texture);

  if (global_id.x >= output_size.x || global_id.y >= output_size.y) {
    return;
  }

  let pixel = vec2<i32>(i32(global_id.x), i32(global_id.y));
  let source_color = textureLoad(source_texture, pixel, 0);
  if (adjustment_parameters.tones.w >= 3.0) {
    let exposed = photographic_adjustments(source_color.rgb, pixel, output_size);
    let adjusted_color = scene_chroma(exposed, adjustment_parameters.chroma.x, adjustment_parameters.chroma.y);
    textureStore(output_texture, pixel, vec4<f32>(adjusted_color, source_color.a));
    return;
  }

  // Versions 1 and 2 use the original guided gains and global curves.
  var adjusted_color = apply_exposure(source_color.rgb, adjustment_parameters.exposure.x);
  let exposure = adjustment_parameters.exposure;
  if (exposure.z != 0.0 || exposure.w != 0.0) {
    let luminance = dot(source_color.rgb,vec3<f32>(0.2627,0.6780,0.0593));
    let log_luminance = log2(max(luminance,exp2(-24.0)));
    let ab = guide_at(pixel, output_size);
    let zone = ab.x*log_luminance + ab.y + exposure.x + exposure.y - log2(MIDDLE_GRAY);
    let shadow_weight = 1.0-smoothstep(-4.0,0.0,zone);
    let highlight_weight = smoothstep(0.0,4.0,zone);
    let correction_ev = 2.0*(exposure.w*shadow_weight + exposure.z*highlight_weight);
    adjusted_color *= exp2(correction_ev);
  }
  if (any(adjustment_parameters.tones.xyz != vec3<f32>(0.0))) {
    let baseline = exp2(exposure.y);
    let luminance = dot(adjusted_color,vec3<f32>(0.2627,0.6780,0.0593))*baseline;
    let mapped = global_luminance(luminance);
    if (luminance > 0.0) {
      adjusted_color *= mapped/luminance;
    } else {
      // Positive Blacks intentionally lifts exact black to a neutral floor.
      adjusted_color = vec3<f32>(mapped/baseline);
    }
  }

  textureStore(output_texture, pixel, vec4<f32>(adjusted_color, source_color.a));
}
