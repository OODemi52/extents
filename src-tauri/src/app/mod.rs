#[cfg(target_os = "macos")]
mod material;
mod state;
mod window;

pub use state::AppState;
pub(crate) use window::{follow_window_size, show_main_window};
