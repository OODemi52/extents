use crate::core::editing::{EditRecipe, ProcessVersion};
use serde::Serialize;

/// Sparse samples from corresponding pixels of the adjusted image and the SDR view.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamutScope {
    pub source_path: String,
    pub process_version: ProcessVersion,
    pub recipe: EditRecipe,
    pub source_kind: &'static str,
    pub source_width: u32,
    pub source_height: u32,
    pub grid_width: u32,
    pub grid_height: u32,
    /// Adjusted RGB, displayed RGB and source alpha. Both triples use linear sRGB axes.
    /// Transparent and non-finite samples are omitted in row-major grid order.
    pub samples: Vec<[f32; 7]>,
}
