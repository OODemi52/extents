use crate::renderer::{DisplayScope, GamutScope};
use serde::Serialize;
use tauri::ipc::Response;

pub(super) trait ScopePacket: Serialize {
    fn pack(self) -> serde_json::Result<Vec<u8>>;
}

/// Four little-endian bytes give the UTF-8 metadata length. The payload starts
/// at the next four-byte boundary, suitable for a WebView typed-array view.
fn header<T: Serialize>(metadata: &T, data_bytes: usize) -> serde_json::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(512 + data_bytes);
    bytes.extend([0u8; 4]);
    serde_json::to_writer(&mut bytes, metadata)?;
    let len = bytes.len() - 4;
    bytes[..4].copy_from_slice(&(len as u32).to_le_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    Ok(bytes)
}

impl ScopePacket for DisplayScope {
    fn pack(mut self) -> serde_json::Result<Vec<u8>> {
        let counts = std::mem::take(&mut self.counts);
        // A waveform column contains at most 8 × 1024 samples on the current grid.
        // Other density plots often fit in 16 bits too, including sparse photographs.
        if counts.iter().all(|&n| n <= u32::from(u16::MAX)) {
            let mut bytes = header(&self, counts.len() * 2)?;
            for count in counts {
                bytes.extend_from_slice(&(count as u16).to_le_bytes());
            }
            Ok(bytes)
        } else {
            let mut bytes = header(&self, counts.len() * 4)?;
            #[cfg(target_endian = "little")]
            bytes.extend_from_slice(bytemuck::cast_slice(&counts));
            #[cfg(target_endian = "big")]
            for count in counts {
                bytes.extend_from_slice(&count.to_le_bytes());
            }
            Ok(bytes)
        }
    }
}

impl ScopePacket for GamutScope {
    fn pack(mut self) -> serde_json::Result<Vec<u8>> {
        let samples = std::mem::take(&mut self.samples);
        let mut bytes = header(&self, samples.len() * 7 * 4)?;
        #[cfg(target_endian = "little")]
        bytes.extend_from_slice(bytemuck::cast_slice(&samples));
        #[cfg(target_endian = "big")]
        for tuple in samples {
            for channel in tuple {
                bytes.extend_from_slice(&channel.to_le_bytes());
            }
        }
        Ok(bytes)
    }
}

pub(super) fn response<T: ScopePacket>(scope: Option<T>, packed: bool) -> Result<Response, String> {
    match scope {
        Some(scope) if packed => scope.pack().map(Response::new),
        legacy => serde_json::to_string(&legacy).map(Response::new),
    }
    .map_err(|error| format!("Could not encode scope: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::editing::{EditRecipe, ProcessVersion};
    use crate::renderer::DisplayScopeKind;

    fn packet_parts(bytes: &[u8]) -> (serde_json::Value, &[u8]) {
        let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        (
            serde_json::from_slice(&bytes[4..4 + len]).unwrap(),
            &bytes[(4 + len).next_multiple_of(4)..],
        )
    }

    #[test]
    fn packets_preserve_exact_counts_and_signed_float_pairs() -> serde_json::Result<()> {
        for value in [65_535_u32, 65_536, 24_000_000] {
            let scope = DisplayScope {
                source_path: "/copié/example.ARW".to_owned(),
                process_version: ProcessVersion::V2,
                recipe: EditRecipe::default(),
                source_kind: "RAW",
                source_width: 6000,
                source_height: 4000,
                kind: DisplayScopeKind::Histogram,
                bin_width: 256,
                bin_height: 1,
                sample_width: 6000,
                sample_height: 4000,
                counts: vec![value, 0, 7],
            };
            let bytes = scope.pack()?;
            let (meta, data) = packet_parts(&bytes);
            assert_eq!(meta["sourcePath"], "/copié/example.ARW");
            if value <= 65_535 {
                assert_eq!(data, [255, 255, 0, 0, 7, 0]);
            } else {
                assert_eq!(data[..4], value.to_le_bytes());
                assert_eq!(data.len(), 12);
            }
        }
        let pair = [-0.25, 1.75, 0.125, 0.0, 1.0, 0.5, 0.75];
        let scope = GamutScope {
            source_path: "p".to_owned(),
            process_version: ProcessVersion::V3,
            recipe: EditRecipe::default(),
            source_kind: "Raster",
            source_width: 1,
            source_height: 1,
            grid_width: 1,
            grid_height: 1,
            samples: vec![pair],
        };
        let bytes = scope.pack()?;
        let (meta, data) = packet_parts(&bytes);
        assert_eq!(meta["samples"], serde_json::json!([]));
        assert_eq!(
            data,
            pair.iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>()
        );
        Ok(())
    }
}
