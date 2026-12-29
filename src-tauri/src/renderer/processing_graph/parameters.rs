use crate::core::editing::{EditRecipe, ProcessVersion, WhiteBalance, WhiteBalanceInspection};
use crate::core::image::source::RasterEncoding;
use crate::renderer::white_balance::{
    raster_absolute, raster_matrix, CameraColor, Illuminant, Matrix,
};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
#[path = "source_white_balance.rs"]
mod source_white_balance;

/// Source-specific development parameters before GPU uniform packing.
#[derive(Debug, Clone)]
pub(in crate::renderer) enum DevelopmentParameters {
    Raster(RasterDevelopmentParameters),
    RawBayer(Box<RawBayerDevelopmentParameters>),
}

/// Development parameters for rendered RGB or grayscale source pixels.
#[derive(Debug, Copy, Clone)]
pub(in crate::renderer) struct RasterDevelopmentParameters {
    encoding: RasterEncoding,
    automatic: Option<Illuminant>,
}

/// Development parameters for one-plane 2x2 Bayer RAW source input.
#[derive(Debug, Clone)]
pub(in crate::renderer) struct RawBayerDevelopmentParameters {
    cfa_pattern: [u32; 4],
    black_levels: [f32; 4],
    white_levels: [f32; 4],
    clipping_levels: [f32; 4],
    color: CameraColor,
    automatic: Option<Illuminant>,
}

impl DevelopmentParameters {
    /// Packs neutral development parameters for raster sRGB source input.
    pub(in crate::renderer) fn from_raster_srgb() -> Self {
        Self::from_raster(RasterEncoding::Srgb)
    }

    pub(in crate::renderer) fn from_raster(encoding: RasterEncoding) -> Self {
        Self::Raster(RasterDevelopmentParameters {
            encoding,
            automatic: None,
        })
    }

    /// Packs source-development parameters for a one-plane 2x2 Bayer RAW source.
    pub(in crate::renderer) fn from_raw_bayer_2x2(
        cfa_pattern: [u32; 4],
        black_levels: [f32; 4],
        white_levels: [f32; 4],
        clipping_levels: [f32; 4],
        color: CameraColor,
    ) -> Self {
        Self::RawBayer(Box::new(RawBayerDevelopmentParameters {
            cfa_pattern,
            black_levels,
            white_levels,
            clipping_levels,
            color,
            automatic: None,
        }))
    }

    fn to_uniform_block(
        &self,
        version: ProcessVersion,
        recipe: &EditRecipe,
    ) -> DevelopmentUniformBlock {
        let mut block = DevelopmentUniformBlock::raster_srgb(version);
        let absolute = recipe
            .white_balance
            .map(|selection| self.resolve(selection));
        match self {
            Self::Raster(raster) => {
                block.raster_is_working =
                    u32::from(raster.encoding == RasterEncoding::LinearRec2020);
                if let Some(white) = absolute {
                    if white != self.shot() {
                        block.set_matrix(raster_absolute(white));
                        block.white_balance[3] = 1.0;
                    }
                } else if recipe.temperature != 0.0 || recipe.tint != 0.0 {
                    block.set_matrix(raster_matrix(recipe.temperature, recipe.tint));
                    block.white_balance[3] = 1.0;
                }
            }
            Self::RawBayer(raw) => {
                let color = match absolute {
                    Some(white) => raw.color.absolute_transform(white),
                    None => raw.color.transform(recipe.temperature, recipe.tint),
                };
                block.cfa_pattern = raw.cfa_pattern;
                block.black_levels = raw.black_levels;
                block.white_levels = raw.white_levels;
                block.clipping_levels = raw.clipping_levels;
                block.white_balance[..3].copy_from_slice(&color.gains);
                block.set_matrix(color.matrix);
            }
        }
        block
    }
}

impl Default for DevelopmentParameters {
    fn default() -> Self {
        Self::from_raster_srgb()
    }
}

/// Packed GPU uniform block consumed by development shaders.
///
/// This layout mirrors `shaders/development/development_bindings.wgsl`. It intentionally
/// remains separate from source-specific Rust parameters so CPU routing and
/// shader memory layout can evolve independently.
#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
struct DevelopmentUniformBlock {
    cfa_pattern: [u32; 4],
    black_levels: [f32; 4],
    white_levels: [f32; 4],
    white_balance: [f32; 4],
    camera_to_working_red: [f32; 4],
    camera_to_working_green: [f32; 4],
    camera_to_working_blue: [f32; 4],
    process_version: u32,
    // The following vec4 starts on a 16-byte boundary in WGSL.
    raster_is_working: u32,
    _padding: [u32; 2],
    clipping_levels: [f32; 4],
}

impl DevelopmentUniformBlock {
    fn raster_srgb(version: ProcessVersion) -> Self {
        Self {
            cfa_pattern: [0, 0, 0, 0],
            black_levels: [0.0, 0.0, 0.0, 0.0],
            white_levels: [1.0, 1.0, 1.0, 1.0],
            white_balance: [1.0, 1.0, 1.0, 0.0],
            camera_to_working_red: [1.0, 0.0, 0.0, 0.0],
            camera_to_working_green: [0.0, 1.0, 0.0, 0.0],
            camera_to_working_blue: [0.0, 0.0, 1.0, 0.0],
            process_version: version.into(),
            raster_is_working: 0,
            _padding: [0; 2],
            clipping_levels: [1.0; 4],
        }
    }

    fn set_matrix(&mut self, matrix: Matrix) {
        self.camera_to_working_red[..3].copy_from_slice(&matrix[0]);
        self.camera_to_working_green[..3].copy_from_slice(&matrix[1]);
        self.camera_to_working_blue[..3].copy_from_slice(&matrix[2]);
    }
}

impl Default for DevelopmentUniformBlock {
    fn default() -> Self {
        Self::raster_srgb(ProcessVersion::default())
    }
}

/// GPU uniform buffer for graph-owned development parameters.
pub(super) struct DevelopmentParametersBuffer {
    source: DevelopmentParameters,
    camera_white_balance: Option<[f32; 3]>,
    buffer: wgpu::Buffer,
}

impl DevelopmentParametersBuffer {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Development Parameters Buffer"),
            contents: bytemuck::bytes_of(&DevelopmentUniformBlock::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            source: DevelopmentParameters::default(),
            camera_white_balance: None,
            buffer,
        }
    }

    pub(super) fn set_source(
        &mut self,
        queue: &wgpu::Queue,
        source: DevelopmentParameters,
        version: ProcessVersion,
        recipe: &EditRecipe,
    ) {
        self.source = source;
        self.update(queue, version, recipe);
    }

    pub(super) fn update(
        &mut self,
        queue: &wgpu::Queue,
        version: ProcessVersion,
        recipe: &EditRecipe,
    ) {
        let block = self.source.to_uniform_block(version, recipe);
        self.camera_white_balance = match self.source {
            DevelopmentParameters::RawBayer(_) => Some([
                block.white_balance[0],
                block.white_balance[1],
                block.white_balance[2],
            ]),
            DevelopmentParameters::Raster(_) => None,
        };
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&block));
    }

    pub(super) fn camera_white_balance(&self) -> Option<[f32; 3]> {
        self.camera_white_balance
    }

    pub(super) fn inspect_white_balance(&self, recipe: &EditRecipe) -> WhiteBalanceInspection {
        self.source.inspect_white_balance(recipe)
    }

    pub(super) fn solve_white_balance_sample(&self, rgb: [f32; 3]) -> anyhow::Result<WhiteBalance> {
        self.source.solve_white_balance_sample(rgb)
    }

    pub(super) fn raster_encoding(&self) -> Option<RasterEncoding> {
        match &self.source {
            DevelopmentParameters::Raster(raster) => Some(raster.encoding),
            DevelopmentParameters::RawBayer(_) => None,
        }
    }

    pub(super) fn raw_pick_clip_levels(&self) -> Option<[f32; 4]> {
        match &self.source {
            DevelopmentParameters::RawBayer(raw) => Some(raw.pick_clip_levels()),
            DevelopmentParameters::Raster(_) => None,
        }
    }

    /// Returns this buffer as a bindable uniform resource.
    pub(super) fn as_entire_binding(&self) -> wgpu::BindingResource<'_> {
        self.buffer.as_entire_binding()
    }
}

/// Graph-owned adjustment parameters consumed by GPU adjustment stages.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Pod, Zeroable)]
pub(super) struct AdjustmentParameters {
    exposure: [f32; 4],
    tones: [f32; 4],
    chroma: [f32; 4],
}

impl AdjustmentParameters {
    /// V3 applies base and user exposure together. V2 uses the base here for tonal weights.
    pub(super) fn from_recipe(
        recipe: &EditRecipe,
        base_exposure_ev: f32,
        version: ProcessVersion,
    ) -> Self {
        Self {
            exposure: [
                recipe.exposure_ev,
                base_exposure_ev,
                recipe.highlights / 100.0,
                recipe.shadows / 100.0,
            ],
            tones: [
                recipe.contrast / 100.0,
                recipe.whites / 100.0,
                recipe.blacks / 100.0,
                u32::from(version) as f32,
            ],
            chroma: match version {
                ProcessVersion::V2 => [0.0; 4],
                ProcessVersion::V3 => {
                    [recipe.saturation / 100.0, recipe.vibrance / 100.0, 0.0, 0.0]
                }
            },
        }
    }
}

impl Default for AdjustmentParameters {
    fn default() -> Self {
        Self::from_recipe(&EditRecipe::default(), 0.0, ProcessVersion::default())
    }
}

/// GPU uniform buffer for graph-owned adjustment parameters.
pub(super) struct AdjustmentParametersBuffer {
    parameters: AdjustmentParameters,
    buffer: wgpu::Buffer,
}

impl AdjustmentParametersBuffer {
    /// Creates a uniform buffer initialized with neutral adjustment parameters.
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let parameters = AdjustmentParameters::default();

        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Adjustment Parameters Buffer"),
            contents: bytemuck::cast_slice(&[parameters]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self { parameters, buffer }
    }

    /// Updates the live adjustment parameters used by graph stages.
    pub(super) fn update(&mut self, queue: &wgpu::Queue, parameters: AdjustmentParameters) -> bool {
        if self.parameters == parameters {
            return false;
        }
        self.parameters = parameters;

        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&[self.parameters]));
        true
    }

    /// Returns this buffer as a bindable uniform resource.
    pub(super) fn as_entire_binding(&self) -> wgpu::BindingResource<'_> {
        self.buffer.as_entire_binding()
    }
}

/// Graph-owned output transform parameters consumed by the display-output stage.
#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub(super) struct OutputTransformParameters {
    display: [u32; 4],
    render: [f32; 4],
}

impl OutputTransformParameters {
    /// Packs the current output transform settings into a uniform block.
    pub(super) fn from_output_transform(
        display_intent: u32,
        base_exposure_ev: f32,
        version: ProcessVersion,
        recipe: &EditRecipe,
    ) -> Self {
        Self {
            display: [display_intent, version.into(), 0, 0],
            render: match version {
                ProcessVersion::V2 => [
                    base_exposure_ev,
                    recipe.saturation / 100.0,
                    recipe.vibrance / 100.0,
                    0.0,
                ],
                ProcessVersion::V3 => [0.0; 4],
            },
        }
    }
}

impl Default for OutputTransformParameters {
    fn default() -> Self {
        Self::from_output_transform(0, 0.0, ProcessVersion::default(), &EditRecipe::default())
    }
}

/// GPU uniform buffer for graph-owned output transform parameters.
pub(super) struct OutputTransformParametersBuffer {
    buffer: wgpu::Buffer,
}

impl OutputTransformParametersBuffer {
    /// Creates a uniform buffer initialized with neutral output transform parameters.
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let parameters = OutputTransformParameters::default();

        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Output Transform Parameters Buffer"),
            contents: bytemuck::cast_slice(&[parameters]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self { buffer }
    }

    /// Updates the live output transform parameters used by graph stages.
    pub(super) fn update(&self, queue: &wgpu::Queue, parameters: OutputTransformParameters) {
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&[parameters]));
    }

    /// Returns this buffer as a bindable uniform resource.
    pub(super) fn as_entire_binding(&self) -> wgpu::BindingResource<'_> {
        self.buffer.as_entire_binding()
    }
}
