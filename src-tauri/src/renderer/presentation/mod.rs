//! Window rendering depends on the shared GPU context and processing graph.
//! Neither the graph nor offscreen rendering needs a window target.

#[cfg(all(feature = "appkit", not(feature = "desktop")))]
use crate::apple::WindowTarget;
#[cfg(feature = "desktop")]
use tauri::WebviewWindow as WindowTarget;

mod display_resources;
#[cfg(test)]
mod display_resources_tests;
mod image_load;
mod image_request;
mod manager;
mod pipeline;
mod renderer;
mod schedule;
mod source_recipe;
mod surface;
mod transform;
mod vertex;
mod viewer;
mod viewport;

pub use self::{
    image_load::FullImageInfo,
    manager::{RendererManager, RendererManagerHandle},
    renderer::Renderer,
    schedule::RenderState,
    surface::SurfaceContext,
    transform::FrameOpening,
    vertex::Vertex,
    viewport::Viewport,
};
