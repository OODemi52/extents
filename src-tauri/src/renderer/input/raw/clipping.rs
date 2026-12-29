use super::{RawSamples, RawSource, RawSourceRect};

/// Some decoders report nominal white below a still useful part of the sensor
/// response. Estimate a reconstruction threshold separately from normalization.
/// Sample one complete Bayer cell per 8×8 sensor pixels in the active crop.
pub(super) fn reconstruction_levels(raw: &RawSource, crop: RawSourceRect) -> [f32; 4] {
    let white = raw.white_levels().values();
    let RawSamples::IntegerU16(samples) = raw.samples() else {
        return white;
    };
    integer_clipping_levels(
        samples,
        raw.dimensions().width() as usize,
        crop,
        raw.black_levels().values(),
        white,
    )
}

fn integer_clipping_levels(
    samples: &[u16],
    stride: usize,
    crop: RawSourceRect,
    black: [f32; 4],
    white: [f32; 4],
) -> [f32; 4] {
    // Pool only slots with identical calibration. A green plane often shows
    // clear saturation even when its red and blue neighbors do not.
    let groups: [usize; 4] = std::array::from_fn(|slot| {
        (0..slot)
            .find(|&i| black[i] == black[slot] && white[i] == white[slot])
            .unwrap_or(slot)
    });
    let right = (crop.x + crop.width) as usize;
    let bottom = crop.y + crop.height;
    let mut tails: [Vec<u16>; 4] = Default::default();
    for dy in 0..crop.height.min(2) {
        for dx in 0..crop.width.min(2) {
            let x = (crop.x + dx) as usize;
            let y = crop.y + dy;
            let slot = (y as usize % 2) * 2 + x % 2;
            let tail = &mut tails[groups[slot]];
            for row in (y..bottom).step_by(8) {
                let start = row as usize * stride;
                for col in (x..right).step_by(8) {
                    let value = samples[start + col];
                    if f32::from(value) <= white[slot] {
                        continue;
                    }
                    // An isolated hot site supplies no evidence of extended
                    // response. Check another site of the same CFA slot.
                    let left_bright = col >= crop.x as usize + 2
                        && f32::from(samples[start + col - 2]) > white[slot];
                    let right_bright =
                        col + 2 < right && f32::from(samples[start + col + 2]) > white[slot];
                    if left_bright || right_bright {
                        tail.push(value);
                    }
                }
            }
        }
    }
    let levels: [f32; 4] =
        std::array::from_fn(|i| plateau_level(&mut tails[i], black[i], white[i]));
    groups.map(|group| levels[group])
}

fn plateau_level(tail: &mut [u16], black: f32, white: f32) -> f32 {
    const MIN_SUPPORT: usize = 32;
    if tail.len() < MIN_SUPPORT || white <= black {
        return white;
    }
    tail.sort_unstable();
    // Trim isolated hot sites and allow modest overshoot from lossy RAW coding.
    let trim = (tail.len() / 200).max(4);
    let supported_peak = f32::from(tail[tail.len() - 1 - trim]);
    let range = white - black;
    if supported_peak < white + 0.02 * range {
        return white;
    }
    // Find the densest 0.8%-wide interval near the upper end. Clipping produces
    // a pile-up at one response level, even with decompression noise around it.
    let width = (0.008 * range).max(1.0);
    let mut left = tail.partition_point(|&v| f32::from(v) < supported_peak - 0.04 * range);
    let upper = tail.partition_point(|&v| f32::from(v) <= supported_peak + width);
    let mut best = left..left;
    for right in left..upper {
        while f32::from(tail[right] - tail[left]) > width {
            left += 1;
        }
        if right + 1 - left > best.len() {
            best = left..right + 1;
        }
    }
    let center = f32::from(tail[best.start + best.len() / 2]);
    let low = tail.partition_point(|&v| f32::from(v) < center - 2.0 * width);
    let high = tail.partition_point(|&v| f32::from(v) < center - width);
    if best.len() >= MIN_SUPPORT && best.len() >= 3 * (high - low).max(1) {
        return center;
    }
    // The frame contains usable data beyond nominal white but no clear
    // plateau. Start the shader's 96.5% confidence shoulder at the supported
    // peak, preserving the observed gradient throughout its measured range.
    black + (supported_peak - black) / 0.965
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nominal_white_changes_only_with_supported_headroom() {
        let white = 12735.0;
        assert_eq!(plateau_level(&mut [65535; 3], 512.0, white), white);
        let mut tail: Vec<u16> = (12736..16383).step_by(9).collect();
        let preserved = plateau_level(&mut tail, 512.0, white);
        assert!(512.0 + (preserved - 512.0) * 0.965 >= 16330.0);
        tail.extend([16383; 96]);
        tail.extend([65535; 3]);
        assert_eq!(plateau_level(&mut tail, 512.0, white), 16383.0);
    }

    #[test]
    fn isolated_hot_sites_do_not_raise_the_reconstruction_level() {
        let crop = RawSourceRect {
            x: 0,
            y: 0,
            width: 1024,
            height: 2,
        };
        let white = [12735.0; 4];
        let mut samples = vec![3000; 2048];
        for x in (0..1024).step_by(8) {
            samples[x] = 65535;
        }
        assert_eq!(
            integer_clipping_levels(&samples, 1024, crop, [512.0; 4], white),
            white
        );
    }
}
