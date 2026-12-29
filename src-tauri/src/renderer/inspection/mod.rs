mod capture;
mod display_scope;
mod gamut;
mod image;
mod pipeline;
mod snapshot;
mod texture;
mod timing;

pub(in crate::renderer) use capture::capture_output_png;
pub use display_scope::{DisplayScope, DisplayScopeKind};
pub use gamut::GamutScope;
pub use image::{ImageInspection, RawImageInspection};
pub use pipeline::PipelineInspection;
pub use snapshot::InspectionSnapshot;
pub use texture::{TextureInspection, TextureResourceInspection};
pub use timing::TimingInspection;
