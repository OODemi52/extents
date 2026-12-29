/// Direct-SDR gamut fit for a color-managed raster proxy, in linear light.
/// Keep this transform in step with `shaders/display_gamut.wgsl`.
pub(super) fn display_srgb(working: [f32; 3]) -> [f32; 3] {
    let rgb = working_to_linear_srgb(working);
    if rgb.iter().all(|channel| (0.0..=1.0).contains(channel)) {
        return rgb;
    }

    let scale = rgb[0].abs().max(rgb[1].abs()).max(rgb[2].abs());
    let rgb = rgb.map(|channel| channel / scale);
    let roots = [
        dot(rgb, [0.41222147, 0.53633255, 0.05144599]).cbrt(),
        dot(rgb, [0.2119035, 0.6806995, 0.10739696]).cbrt(),
        dot(rgb, [0.08830246, 0.28171885, 0.6299787]).cbrt(),
    ];
    let lightness = dot(roots, [0.21045426, 0.7936178, -0.004072047]);
    if lightness <= 0.0 {
        return [0.0; 3];
    }
    let neutral = lightness * lightness * lightness;
    let white = 1.0 / scale.max(1e-30);
    if neutral >= white {
        return [1.0; 3];
    }

    // Moving along one Oklab hue scales each cone-root offset from neutral.
    let offsets = roots.map(|root| root - lightness);
    let minimum = [0.7824439, 0.5544836, 0.59833914];
    let maximum = [1.248334, 1.3418785, 2.3049319];
    let mut limit = lightness;
    for i in 0..3 {
        let next = offsets[(i + 1) % 3];
        limit = limit
            .max((minimum[i] * next - offsets[i]) / (1.0 - minimum[i]))
            .max((offsets[i] - maximum[i] * next) / (maximum[i] - 1.0));
    }
    let mut fraction = lightness / limit;
    let peak_offset = offsets[0].max(offsets[1]).max(offsets[2]);
    let headroom = white.cbrt() - lightness;
    if peak_offset > headroom {
        fraction = fraction.min(headroom.max(0.0) / peak_offset.max(1e-30));
    }
    let cones = offsets.map(|offset| (lightness + fraction * offset).powi(3));
    let color = [
        dot(cones, [4.0767417, -3.3077116, 0.23096994]),
        dot(cones, [-1.268438, 2.6097574, -0.3413194]),
        dot(cones, [-0.004196086, -0.7034186, 1.7076147]),
    ];
    let low = color[0].min(color[1]).min(color[2]);
    let high = color[0].max(color[1]).max(color[2]);
    let mut rgb_fraction = 1.0_f32;
    if low < 0.0 {
        rgb_fraction = neutral / (neutral - low);
    }
    if high > white {
        rgb_fraction = rgb_fraction.min((white - neutral) / (high - neutral));
    }
    color.map(|channel| ((neutral + rgb_fraction * (channel - neutral)) * scale).clamp(0.0, 1.0))
}

pub(super) fn working_to_linear_srgb([red, green, blue]: [f32; 3]) -> [f32; 3] {
    let red_delta = red - green;
    let blue_delta = blue - green;
    [
        green + 1.660491 * red_delta - 0.07284986 * blue_delta,
        green - 0.12455048 * red_delta - 0.008349422 * blue_delta,
        green - 0.018150764 * red_delta + 1.1187297 * blue_delta,
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
