use serde::{Deserialize, Serialize};

/// Selects the rendering math independently of the sidecar schema and app release.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
#[repr(u32)]
pub enum ProcessVersion {
    V2 = 2,
    #[default]
    V3 = 3,
}

// Read a saved version number and check that Extents supports it.
impl TryFrom<u32> for ProcessVersion {
    type Error = String;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            // The original exposure-only recipe renders identically under v2
            // with its five missing controls defaulted to zero.
            1 | 2 => Ok(Self::V2),
            3 => Ok(Self::V3),
            _ => Err(format!("unsupported process version {value}")),
        }
    }
}

// Write the selected process as a number in the sidecar.
impl From<ProcessVersion> for u32 {
    fn from(value: ProcessVersion) -> Self {
        value as u32
    }
}
