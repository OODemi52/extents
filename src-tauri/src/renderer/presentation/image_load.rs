use std::time::Instant;

use crate::background;
use crate::core::sidecar::{load_sidecar, Sidecar};
use crate::renderer::input::{build_input_from_path, Input};

/// Warnings for the full source belong to the matching load receipt only.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullImageInfo {
    pub profile_fallback: bool,
}

pub(super) struct DecodedInput {
    pub input: Input,
    pub build_ms: f64,
    pub saved: Option<Sidecar>,
}

/// The full image and its optional saved recipe are decoded off the UI thread.
/// A temporary JPEG has no sidecar of its own.
pub(super) async fn decode_input(path: String, full: bool) -> Result<DecodedInput, String> {
    background::spawn_blocking(move || {
        let start = Instant::now();
        let input = build_input_from_path(&path).map_err(|error| format!("{error:#}"))?;
        let build_ms = start.elapsed().as_secs_f64() * 1000.0;
        let saved = if full {
            load_sidecar(&path)
                .map_err(|error| log::warn!("[Renderer] {error}"))
                .ok()
        } else {
            None
        };
        Ok(DecodedInput {
            input,
            build_ms,
            saved,
        })
    })
    .await
    .map_err(|error| format!("Image decode worker failed: {error}"))?
}
