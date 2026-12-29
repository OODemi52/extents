//! Window-independent rendering using the desktop's source decoder and GPU graph.

use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use serde::Serialize;

use super::context::GpuContext;
use super::input::build_input_from_path;
use super::inspection::{ImageInspection, PipelineInspection, RawImageInspection};
use super::output::RenderSettings;
use super::processing_graph::ImageProcessingGraph;
use crate::core::editing::{EditRecipe, ProcessVersion};

/// Identifies the file that was actually decoded. This is not a content hash.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceIdentity {
    pub path: PathBuf,
    pub file_size: u64,
    pub modified_unix_ms: Option<u64>,
}

/// Wall-clock measurements including GPU completion, not GPU timestamp queries.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadTimings {
    pub input_build_ms: f64,
    pub gpu_setup_ms: f64,
    pub source_development_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderMetadata {
    pub source: SourceIdentity,
    pub recipe: EditRecipe,
    pub settings: RenderSettings,
    pub image: ImageInspection,
    pub pipeline: PipelineInspection,
    pub width: u32,
    pub height: u32,
    pub color_space: &'static str,
    /// Paid once by `open`, retained here for comparison with iteration costs.
    pub load_timings: LoadTimings,
    pub adjustment_ms: f64,
    /// Includes optional downsampling, GPU completion, transfer and sRGB conversion.
    pub readback_ms: f64,
}

/// Display pixels and the recipe that produced them. File I/O is optional.
pub struct RenderedImage {
    pub pixels: RgbaImage,
    pub metadata: RenderMetadata,
}

impl RenderedImage {
    /// Encodes in memory for a file writer or a future image-input adapter.
    pub fn png_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
            .write_image(
                self.pixels.as_raw(),
                self.pixels.width(),
                self.pixels.height(),
                ExtendedColorType::Rgba8,
            ) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        Ok(bytes)
    }
}

/// Owns one developed image. Repeated renders retain its GPU resources.
/// This does not read or write sidecars or participate in desktop selection state.
pub struct OffscreenImage {
    graph: ImageProcessingGraph,
    gpu: GpuContext,
    source: SourceIdentity,
    image: ImageInspection,
    pipeline: PipelineInspection,
    load_timings: LoadTimings,
}

impl OffscreenImage {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_process_version(path, ProcessVersion::default())
    }

    pub fn open_with_process_version(
        path: impl AsRef<Path>,
        process_version: ProcessVersion,
    ) -> Result<Self> {
        let path = match path
            .as_ref()
            .canonicalize()
            .context("cannot resolve source image")
        {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let before = match std::fs::metadata(&path).context("cannot inspect source image") {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        ensure!(before.is_file(), "source must be an image file");
        let path_str = match path.to_str().context("source path must be valid UTF-8") {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        let start = Instant::now();
        let input = match build_input_from_path(path_str) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let input_build_ms = elapsed_ms(start);
        let after = match std::fs::metadata(&path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        ensure!(
            before.len() == after.len() && before.modified().ok() == after.modified().ok(),
            "source changed while it was being decoded; retry the request"
        );

        let dimensions = input.image().dimensions();
        let development = input.development_source();
        let output = input.output_transform();
        let image = ImageInspection {
            source_kind: development.source_kind().to_string(),
            width: dimensions.width(),
            height: dimensions.height(),
            has_transparency: input.image().has_transparency(),
            raw: input
                .source_metadata()
                .raw_metadata()
                .map(RawImageInspection::from_source_metadata),
        };
        let pipeline = PipelineInspection {
            process_version,
            development_source: development.label().to_string(),
            display_intent: output.display_intent().label().to_string(),
            base_exposure_ev: Some(output.base_exposure_ev(process_version)),
            user_exposure_ev: 0.0,
            camera_white_balance: None,
            white_balance: None,
        };
        let source = SourceIdentity {
            path,
            file_size: before.len(),
            modified_unix_ms: before
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|duration| u64::try_from(duration.as_millis()).ok()),
        };

        let start = Instant::now();
        let gpu = match GpuContext::new() {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let limit = gpu.device.limits().max_texture_dimension_2d;
        ensure!(
            image.width <= limit && image.height <= limit,
            "source dimensions {}x{} exceed GPU texture limit {}",
            image.width,
            image.height,
            limit
        );
        let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        match gpu.device.poll(wgpu::PollType::Wait) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let gpu_setup_ms = elapsed_ms(start);

        let start = Instant::now();
        graph.set_input(&gpu.device, &gpu.queue, &input, process_version);
        if let Err(error) = gpu.device.poll(wgpu::PollType::Wait) {
            return Err(error.into());
        }
        let source_development_ms = elapsed_ms(start);

        Ok(Self {
            graph,
            gpu,
            source,
            image,
            pipeline,
            load_timings: LoadTimings {
                input_build_ms,
                gpu_setup_ms,
                source_development_ms,
            },
        })
    }

    /// Applies an absolute recipe to the retained source, then returns display pixels.
    pub fn render(
        &mut self,
        recipe: &EditRecipe,
        settings: &RenderSettings,
    ) -> Result<RenderedImage> {
        self.render_with_process_version(recipe, settings, self.graph.process_version())
    }

    /// A version switch redevelops retained Bayer samples before applying the edits.
    pub fn render_with_process_version(
        &mut self,
        recipe: &EditRecipe,
        settings: &RenderSettings,
        process_version: ProcessVersion,
    ) -> Result<RenderedImage> {
        if let Err(error) = settings.validate() {
            return Err(error.into());
        }
        if let Err(error) = recipe.validate() {
            return Err(error.into());
        }

        let start = Instant::now();
        self.graph
            .set_recipe(&self.gpu.device, &self.gpu.queue, recipe, process_version);
        if let Err(error) = self.gpu.device.poll(wgpu::PollType::Wait) {
            return Err(error.into());
        }
        let adjustment_ms = elapsed_ms(start);

        let start = Instant::now();
        let pixels =
            match self
                .graph
                .read_display_output(&self.gpu.device, &self.gpu.queue, settings)
            {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
        let readback_ms = elapsed_ms(start);
        let mut pipeline = self.pipeline.clone();
        pipeline.process_version = process_version;
        pipeline.base_exposure_ev = Some(self.graph.base_exposure_ev());
        pipeline.user_exposure_ev = recipe.exposure_ev;
        pipeline.camera_white_balance = self.graph.camera_white_balance();
        pipeline.white_balance = Some(self.graph.white_balance_inspection());
        let metadata = RenderMetadata {
            source: self.source.clone(),
            recipe: recipe.clone(),
            settings: *settings,
            image: self.image.clone(),
            pipeline,
            width: pixels.width(),
            height: pixels.height(),
            color_space: "sRGB",
            load_timings: self.load_timings.clone(),
            adjustment_ms,
            readback_ms,
        };
        Ok(RenderedImage { pixels, metadata })
    }
}

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::output::RenderSize;
    use std::time::SystemTime;

    struct Fixture(PathBuf);

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0.join("source.png"));
            let _ = std::fs::remove_file(self.0.join("source.png.exts"));
            let _ = std::fs::remove_file(self.0.join("checkpoint.png"));
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[test]
    #[ignore = "requires a working GPU adapter; run with --include-ignored"]
    fn gpu_preview_preserves_source_and_applies_absolute_exposure() -> Result<()> {
        let unique = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
        .as_nanos();
        let fixture = Fixture(
            std::env::temp_dir().join(format!("extents-offscreen-{}-{unique}", std::process::id())),
        );
        match std::fs::create_dir(&fixture.0) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let path = fixture.0.join("source.png");
        match RgbaImage::from_pixel(64, 32, image::Rgba([64, 96, 128, 128])).save(&path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let source_before = match std::fs::read(&path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let sidecar = fixture.0.join("source.png.exts");
        match std::fs::write(&sidecar, b"existing sidecar must not be read or changed") {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        let mut image = match OffscreenImage::open(&path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let full = RenderSettings {
            size: RenderSize::Full,
        };
        let neutral = image.render(&EditRecipe::default(), &full)?;
        let bright = image.render(
            &EditRecipe {
                exposure_ev: 1.0,
                ..Default::default()
            },
            &full,
        )?;
        let dark = image.render(
            &EditRecipe {
                exposure_ev: -1.0,
                ..Default::default()
            },
            &full,
        )?;
        let restored = image.render(&EditRecipe::default(), &full)?;
        for (preview, expected) in [
            (&neutral, [64, 96, 128]),
            (&bright, [90, 133, 176]),
            (&dark, [44, 68, 92]),
        ] {
            let pixel = preview.pixels.get_pixel(32, 16);
            for channel in 0..3 {
                assert!(
                    pixel[channel].abs_diff(expected[channel]) <= 1,
                    "actual {pixel:?}, expected {expected:?}"
                );
            }
            assert_eq!(pixel[3], 128);
        }
        assert_eq!(neutral.pixels, restored.pixels);
        assert_eq!(neutral.pixels.dimensions(), (64, 32));
        assert_eq!(neutral.metadata.settings, full);
        let checkpoint = fixture.0.join("checkpoint.png");
        match image.graph.capture_display_output_png(
            &image.gpu.device,
            &image.gpu.queue,
            &checkpoint,
        ) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(
            match image::open(checkpoint) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
            .into_rgba8(),
            neutral.pixels
        );
        assert_eq!(bright.metadata.recipe.exposure_ev, 1.0);
        assert_eq!(bright.metadata.pipeline.user_exposure_ev, 1.0);
        assert_eq!(bright.metadata.image.width, 64);
        assert_eq!(
            bright.metadata.source.path,
            match path.canonicalize() {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
        );
        let fitted = RenderSettings {
            size: RenderSize::Fit { max_long_edge: 16 },
        };
        let small = match image.render(&EditRecipe::default(), &fitted) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(small.pixels.dimensions(), (16, 8));
        assert_eq!((small.metadata.width, small.metadata.height), (16, 8));
        let decoded = match image::load_from_memory(&match small.png_bytes() {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
        .into_rgba8();
        assert_eq!(small.pixels, decoded);
        assert_eq!(small.metadata.settings, fitted);
        let no_upscale = match image.render(&EditRecipe::default(), &RenderSettings::default()) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(no_upscale.pixels, neutral.pixels);
        assert!(image
            .render(
                &EditRecipe::default(),
                &RenderSettings {
                    size: RenderSize::Fit { max_long_edge: 0 }
                }
            )
            .is_err());
        assert!(image
            .render(
                &EditRecipe {
                    exposure_ev: f32::NAN,
                    ..Default::default()
                },
                &full
            )
            .is_err());
        assert_eq!(
            match std::fs::read(&path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            source_before
        );
        assert_eq!(
            match std::fs::read(&sidecar) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            b"existing sidecar must not be read or changed"
        );
        eprintln!(
            "load: {:?}; warm adjustment: {:.2} ms; readback: {:.2} ms",
            small.metadata.load_timings, small.metadata.adjustment_ms, small.metadata.readback_ms
        );
        Ok(())
    }
}
