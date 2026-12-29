use lcms2::{Profile, Tag, TagSignature, ThreadContext};

/// Compare all representable 8-bit inputs to the IEC sRGB transfer and the
/// D50-adapted sRGB colorant matrix. ICC names do not identify calibrations.
pub(super) fn is_standard_srgb(profile: &Profile<ThreadContext>) -> bool {
    use TagSignature::*;
    if !profile.is_matrix_shaper()
        || [
            AToB0Tag, AToB1Tag, AToB2Tag, DToB0Tag, DToB1Tag, DToB2Tag, DToB3Tag,
        ]
        .into_iter()
        .any(|tag| profile.has_tag(tag))
    {
        return false;
    }
    let columns = [
        (RedColorantTag, [0.43607, 0.22249, 0.01392]),
        (GreenColorantTag, [0.38515, 0.71687, 0.09708]),
        (BlueColorantTag, [0.14307, 0.06061, 0.71410]),
    ];
    if !columns
        .into_iter()
        .all(|(tag, expected)| match profile.read_tag(tag) {
            Tag::CIEXYZ(xyz) => [xyz.X, xyz.Y, xyz.Z]
                .into_iter()
                .zip(expected)
                .all(|(v, r)| (v - r).abs() < 0.0002),
            _ => false,
        })
    {
        return false;
    }
    [RedTRCTag, GreenTRCTag, BlueTRCTag].into_iter().all(|tag| {
        let Tag::ToneCurve(curve) = profile.read_tag(tag) else {
            return false;
        };
        (0..=255).all(|code| {
            let encoded = code as f32 / 255.0;
            let linear = if encoded <= 0.04045 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            };
            // A tabulated ICC TRC can differ by an encoded 16-bit rounding step.
            (curve.eval(encoded) - linear).abs() < 0.000035
        })
    })
}
