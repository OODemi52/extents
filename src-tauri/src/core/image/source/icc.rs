use anyhow::{bail, ensure, Context, Result};
use image::{ColorType, DynamicImage, Rgba32FImage};
use lcms2::{
    CIExyY, CIExyYTRIPLE, ColorSpaceSignature, DisallowCache, Flags, Intent, PixelFormat, Profile,
    ThreadContext, ToneCurve, Transform,
};
use rayon::prelude::*;

#[path = "srgb_profile.rs"]
mod srgb_profile;

/// D65, BT.2020 primaries and a unit tone curve. Little CMS performs the
/// adaptation through the embedded profile's connection space.
fn linear_rec2020(context: &ThreadContext) -> Result<Profile<ThreadContext>> {
    let xy = |x, y| CIExyY { x, y, Y: 1.0 };
    let primaries = CIExyYTRIPLE {
        Red: xy(0.708, 0.292),
        Green: xy(0.170, 0.797),
        Blue: xy(0.131, 0.046),
    };
    let linear = ToneCurve::new(1.0);
    Profile::new_rgb_context(context, &xy(0.3127, 0.3290), &primaries, &[&linear; 3])
        .context("Could not create linear Rec.2020 profile")
}

type FloatTransform<I, O> = Transform<I, O, ThreadContext, DisallowCache>;

/// None means every possible 8-bit sample is already standard encoded sRGB.
/// Each transform is specific to one image, including its lookup-table intent.
/// Floating formats and NO_OPTIMIZE avoid bounded integer intermediates.
pub(super) fn convert(image: &DynamicImage, bytes: &[u8]) -> Result<Option<Rgba32FImage>> {
    let context = ThreadContext::new();
    let source =
        match Profile::new_icc_context(&context, bytes).context("Invalid embedded ICC profile") {
            Ok(profile) => profile,
            Err(error) => return Err(error),
        };
    let color = image.color();
    if matches!(
        color,
        ColorType::Rgb8 | ColorType::Rgba8 | ColorType::L8 | ColorType::La8
    ) && srgb_profile::is_standard_srgb(&source)
    {
        return Ok(None);
    }
    let target = match linear_rec2020(&context) {
        Ok(profile) => profile,
        Err(error) => return Err(error),
    };
    let flags = Flags::NO_CACHE | Flags::NO_OPTIMIZE;
    let intent = Intent::RelativeColorimetric;
    match source.color_space() {
        ColorSpaceSignature::RgbData => {
            let transform = FloatTransform::<[f32;4], [f32;4]>::new_flags_context(
                &context, &source, PixelFormat::RGBA_FLT, &target, PixelFormat::RGBA_FLT,
                intent, flags | Flags::COPY_ALPHA,
            );
            let transform = match transform.context("Could not build RGB ICC transform") {
                Ok(transform) => transform,
                Err(error) => return Err(error),
            };
            let mut pixels = image.to_rgba32f();
            pixels.as_flat_samples_mut().samples.par_chunks_mut(4*4096).for_each(|block| {
                transform.transform_in_place(bytemuck::cast_slice_mut(block));
            });
            Ok(Some(pixels))
        }
        ColorSpaceSignature::GrayData => {
            ensure!(!color.has_color(), "A grayscale ICC profile cannot describe RGB raster samples");
            let transform = FloatTransform::<f32,[f32;3]>::new_flags_context(
                &context, &source, PixelFormat::GRAY_FLT, &target, PixelFormat::RGB_FLT, intent, flags,
            );
            let transform = match transform.context("Could not build grayscale ICC transform") {
                Ok(transform) => transform,
                Err(error) => return Err(error),
            };
            let mut pixels = image.to_rgba32f();
            pixels.as_flat_samples_mut().samples.par_chunks_mut(4*4096).for_each_init(
                || (Vec::new(), Vec::new()),
                |(gray, rgb), block| {
                    gray.clear();
                    gray.extend(block.chunks_exact(4).map(|pixel| pixel[0]));
                    rgb.resize(gray.len(), [0.0;3]);
                    transform.transform_pixels(gray, rgb);
                    for (dst, transformed) in block.chunks_exact_mut(4).zip(rgb.iter()) {
                        dst[..3].copy_from_slice(transformed);
                    }
                },
            );
            Ok(Some(pixels))
        }
        space => bail!("Embedded {space:?} ICC profile requires original device channels; the raster decoder supplies RGB or grayscale"),
    }
}
