#[cfg(all(feature = "appkit", not(feature = "desktop")))]
use crate::apple::WindowTarget;
#[cfg(feature = "desktop")]
use tauri::WebviewWindow as WindowTarget;

mod context;
mod display_resources;
#[cfg(test)]
mod display_resources_tests;
mod image_load;
mod image_request;
mod input;
mod inspection;
mod manager;
pub mod offscreen;
pub mod output;
mod pipeline;
mod processing_graph;
mod renderer;
mod schedule;
mod source_recipe;
mod texture;
mod transform;
mod vertex;
mod viewer;
mod viewport;
mod white_balance;

pub use context::GpuContext;
pub use context::SurfaceContext;
pub use image_load::FullImageInfo;
pub use inspection::{DisplayScope, DisplayScopeKind, GamutScope, InspectionSnapshot};
pub use manager::{RendererManager, RendererManagerHandle};
pub use renderer::Renderer;
pub use schedule::RenderState;
pub use transform::FrameOpening;
pub use vertex::Vertex;
pub use viewport::Viewport;
