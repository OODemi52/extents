use std::io::Cursor;

use image::{
    codecs::png::PngEncoder, DynamicImage, ImageBuffer, ImageEncoder, ImageReader, LumaA, Rgba,
};
use moxcms::ColorProfile;

use super::raster::{decode_raster_preview, RasterEncoding, RasterSource};
use crate::core::image::orientation::Orientation;

fn png(image: DynamicImage, profile: Option<Vec<u8>>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(&mut bytes);
    if let Some(icc) = profile {
        encoder.set_icc_profile(icc).unwrap();
    }
    image.write_with_encoder(encoder).unwrap();
    bytes
}

fn reader(bytes: &[u8]) -> ImageReader<Cursor<&[u8]>> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
}

#[test]
fn icc_wide_primaries_survive_in_working_light_and_alpha_is_unchanged() {
    let pixels = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(1, 1, Rgba([255, 0, 0, 89])));
    for profile in [
        ColorProfile::new_display_p3(),
        ColorProfile::new_pro_photo_rgb(),
    ] {
        let data = png(pixels.clone(), Some(profile.encode().unwrap()));
        let (image, encoding) = RasterSource::decode(reader(&data), None)
            .unwrap()
            .into_texels();
        assert_eq!(encoding, RasterEncoding::LinearRec2020);
        let [r, g, b, a] = image.get_pixel(0, 0).0;
        let linear = encoding.to_linear_srgb([r, g, b]);
        assert!(
            linear[0] > 1.22 && linear[1] < -0.041 && linear[2] < -0.001,
            "wide primary was clipped: working={r},{g},{b}, sRGB={linear:?}"
        );
        assert_eq!(a, 89.0 / 255.0);
    }
}

#[test]
fn icc_profiled_16bit_gray_and_rgb_keep_sub_byte_detail_and_orientation() {
    // Gamma-two gray at half code is one quarter of display-linear white.
    let gray = DynamicImage::ImageLumaA16(ImageBuffer::from_fn(2, 1, |x, _| {
        LumaA([32768 + x as u16, 32123])
    }));
    let data = png(
        gray,
        Some(ColorProfile::new_gray_with_gamma(2.0).encode().unwrap()),
    );
    let (image, encoding) = RasterSource::decode(reader(&data), Some(Orientation::Rotate90))
        .unwrap()
        .into_texels();
    assert_eq!(encoding, RasterEncoding::LinearRec2020);
    assert_eq!(image.dimensions(), (1, 2));
    let [r, g, b, a] = image.get_pixel(0, 0).0;
    assert!(
        r > 0.2497 && r < 0.2503 && (g - r).abs() < 0.0003 && (b - r).abs() < 0.0003,
        "{r} {g} {b}"
    );
    assert!((a - 32123.0 / 65535.0).abs() < 1e-7);
    assert!(
        image.get_pixel(0, 1)[0] - r > 0.000009,
        "Adjacent 16-bit gray codes were lost"
    );
    let preview = decode_raster_preview(reader(&data)).unwrap();
    assert_eq!(preview.dimensions(), (2, 1));
    assert_eq!(preview.get_pixel(0, 0).0, [137, 137, 137, 125]);

    let patch = DynamicImage::ImageRgba16(ImageBuffer::from_fn(2, 1, |x, _| {
        Rgba([32768 + x as u16, 1024, 2048, 65535])
    }));
    for profile in [None, Some(ColorProfile::new_display_p3().encode().unwrap())] {
        let bytes = png(patch.clone(), profile);
        let (image, _) = RasterSource::decode(reader(&bytes), None)
            .unwrap()
            .into_texels();
        assert!(image.get_pixel(1, 0)[0] > image.get_pixel(0, 0)[0]);
    }
}

#[test]
fn native_srgb_fast_path_checks_primaries_and_transfer_and_handles_bad_icc() {
    let patch = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(2, 1, Rgba([57, 103, 91, 108])));
    let standard = lcms2::Profile::new_srgb().icc().unwrap();
    let mut custom = ColorProfile::new_from_slice(&standard).unwrap();
    custom.green_trc = Some(moxcms::curve_from_gamma(1.8));
    let incompatible_gray = ColorProfile::new_gray_with_gamma(2.2).encode().unwrap();
    for (profile, expected) in [
        (None, RasterEncoding::Srgb),
        (Some(standard), RasterEncoding::EmbeddedSrgb),
        (
            Some(custom.encode().unwrap()),
            RasterEncoding::LinearRec2020,
        ),
        (Some(vec![12; 160]), RasterEncoding::ProfileFallback),
        (Some(incompatible_gray), RasterEncoding::ProfileFallback),
    ] {
        let bytes = png(patch.clone(), profile);
        let (pixels, encoding) = RasterSource::decode(reader(&bytes), None)
            .unwrap()
            .into_texels();
        assert_eq!(encoding, expected);
        if encoding != RasterEncoding::LinearRec2020 {
            let preview = decode_raster_preview(reader(&bytes)).unwrap();
            assert_eq!(preview.get_pixel(0, 0).0, [57, 103, 91, 108]);
            assert_eq!(pixels.get_pixel(0, 0)[2], 91.0 / 255.0);
        }
    }
}

#[test]
fn primary_tiff_icc_tag_defines_the_grayscale_transfer() {
    let mut file = Cursor::new(Vec::new());
    {
        let mut tiff = tiff::encoder::TiffEncoder::new(&mut file).unwrap();
        let mut page = tiff
            .new_image::<tiff::encoder::colortype::Gray16>(2, 1)
            .unwrap();
        let gamma = ColorProfile::new_gray_with_gamma(1.0).encode().unwrap();
        page.encoder()
            .write_tag(tiff::tags::Tag::IccProfile, gamma.as_slice())
            .unwrap();
        page.write_data(&[32768, 32769]).unwrap();
    }
    let bytes = file.into_inner();
    let (pixels, encoding) = RasterSource::decode(reader(&bytes), None)
        .unwrap()
        .into_texels();
    assert_eq!(encoding, RasterEncoding::LinearRec2020);
    let first = pixels.get_pixel(0, 0)[0];
    assert!((first - 0.5).abs() < 0.0003);
    assert!(pixels.get_pixel(1, 0)[0] > first);
    let preview = decode_raster_preview(reader(&bytes)).unwrap();
    assert_eq!(preview.get_pixel(0, 0).0, [188, 188, 188, 255]);
}

#[test]
fn profiled_red_can_exceed_and_go_negative_in_rec2020_with_independent_trcs() {
    // ROMM red's D50 XYZ is (0.79777, 0.28807, 0). Bradford D50->D65
    // followed by XYZ->Rec.2020 gives (1.20066, -0.06994, 0.00554).
    let mut unequal_trcs = ColorProfile::new_pro_photo_rgb();
    unequal_trcs.green_trc = Some(moxcms::curve_from_gamma(2.1));
    for profile in [ColorProfile::new_pro_photo_rgb(), unequal_trcs] {
        let patch =
            DynamicImage::ImageRgba16(ImageBuffer::from_pixel(1, 1, Rgba([65535, 0, 0, 65535])));
        let bytes = png(patch, Some(profile.encode().unwrap()));
        let (pixels, _) = RasterSource::decode(reader(&bytes), None)
            .unwrap()
            .into_texels();
        let rgba = pixels.get_pixel(0, 0).0;
        for (actual, expected) in rgba[..3].iter().zip([1.20066, -0.06994, 0.00554]) {
            assert!((actual - expected).abs() < 0.002, "{rgba:?}");
        }
    }
}

#[test]
fn icc_lookup_table_with_only_atob0_is_used_for_relative_colorimetric_import() {
    // A 17^3 RGB->Lab CLUT generated from sRGB after interchanging G and B.
    // It carries only the ICC v2 A2B0 table, with no matrix/shaper fallback.
    let bytes = png(
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(1, 1, Rgba([32, 192, 96, 125]))),
        Some(include_bytes!("tests/green-blue-swap.icc").to_vec()),
    );
    let (_, encoding) = RasterSource::decode(reader(&bytes), None)
        .unwrap()
        .into_texels();
    assert_eq!(encoding, RasterEncoding::LinearRec2020);
    let preview = decode_raster_preview(reader(&bytes)).unwrap();
    let rgba = preview.get_pixel(0, 0).0;
    for (actual, expected) in rgba.into_iter().zip([32u8, 96, 192, 125]) {
        assert!(actual.abs_diff(expected) <= 2, "{rgba:?}");
    }
}
