// Offscreen rendering needs a GPU device and queue, but no window or swapchain.
mod context;
mod input;
mod inspection;
pub mod offscreen;
pub mod output;
mod processing_graph;
mod texture;
mod white_balance;

pub use context::GpuContext;
pub use inspection::{DisplayScope, DisplayScopeKind, GamutScope, InspectionSnapshot};

// Host features own the active document, viewer and presentation loop.
#[cfg(all(feature = "appkit", not(feature = "desktop")))]
use crate::apple::WindowTarget;
#[cfg(feature = "desktop")]
use tauri::WebviewWindow as WindowTarget;

#[cfg(any(feature = "desktop", feature = "appkit"))]
mod display_resources;
#[cfg(all(test, any(feature = "desktop", feature = "appkit")))]
mod display_resources_tests;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod image_load;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod image_request;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod manager;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod pipeline;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod renderer;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod schedule;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod source_recipe;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod transform;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod vertex;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod viewer;
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod viewport;

#[cfg(any(feature = "desktop", feature = "appkit"))]
pub use self::{
    context::SurfaceContext,
    image_load::FullImageInfo,
    manager::{RendererManager, RendererManagerHandle},
    renderer::Renderer,
    schedule::RenderState,
    transform::FrameOpening,
    vertex::Vertex,
    viewport::Viewport,
};
