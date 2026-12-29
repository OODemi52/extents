use crate::core::editing::{EditRecipe, ProcessVersion};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayScopeKind {
    Histogram,
    Waveform,
    Vectorscope,
    CieXy,
    CieUv,
}

/// Count planes for the final display-linear sRGB texture of the identified frame.
/// Each visible, finite texel has unit weight, including partially transparent texels.
/// The code-based scopes apply the sRGB transfer function. Histogram bins represent
/// 8-bit output codes and full-range BT.709 Y′ derived from those codes.
/// The waveform groups the same codes by horizontal source position. Vectorscope
/// axes are BT.709 Cb, Cr over −0.5..0.5. Chromaticity uses linear sRGB and XYZ D65.
/// xy spans 0..0.8 horizontally and 0..0.9 vertically. Both u′v′ axes span 0..0.65.
/// Black has undefined chromaticity and is omitted from both CIE plots.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayScope {
    pub source_path: String,
    pub process_version: ProcessVersion,
    pub recipe: EditRecipe,
    pub source_kind: &'static str,
    pub source_width: u32,
    pub source_height: u32,
    pub kind: DisplayScopeKind,
    pub bin_width: u32,
    pub bin_height: u32,
    /// The histogram uses every source pixel. The density scopes read centered grid texels.
    pub sample_width: u32,
    pub sample_height: u32,
    /// Channel-major R, G, B, Y′ for histogram and waveform. Other scopes have one plane.
    /// Within a plane, y * bin_width + x, with increasing y measured up from the bottom.
    pub counts: Vec<u32>,
}
