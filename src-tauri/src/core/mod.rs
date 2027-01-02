pub mod cache;
pub mod db;
pub mod editing;
pub mod image;
// Capture requires the active window's renderer. Checkpoint storage lives in db.
#[cfg(any(feature = "desktop", feature = "appkit"))]
pub mod inspection;
pub mod sidecar;
