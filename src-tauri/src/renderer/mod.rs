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

// Keep the existing renderer API for both hosts.
#[cfg(any(feature = "desktop", feature = "appkit"))]
mod presentation;
#[cfg(any(feature = "desktop", feature = "appkit"))]
pub use presentation::*;
