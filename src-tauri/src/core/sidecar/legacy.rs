//! Before full-filename sidecars, a RAW and JPEG could share one edit file.
//! Offer the old exposure only to the recorded owner. Never load it as a save.
use super::{document, Sidecar};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExposureOnly {
    exposure_ev: f32,
}

impl Sidecar {
    pub(crate) fn legacy_exposure(&self) -> Option<f32> {
        if self.revision()?.document.is_some() {
            return None;
        }
        let path = Path::new(&self.source.path_hint);
        let bytes = document(&path.with_extension("exts")).ok()??;
        matching_exposure(path, &bytes)
    }
}

fn matching_exposure(path: &Path, bytes: &[u8]) -> Option<f32> {
    let saved: Sidecar = serde_json::from_slice(bytes).ok()?;
    if saved.version != super::SIDECAR_VERSION
        || saved.app.name != env!("CARGO_PKG_NAME")
        || Path::new(&saved.source.path_hint) != path
        || saved.source.blake3.is_some()
        || saved.revision.is_some()
    {
        return None;
    }
    // Expanded experimental recipes have different rendering assumptions.
    #[derive(Deserialize)]
    struct OldEdit {
        recipe: ExposureOnly,
    }
    let ev = serde_json::from_slice::<OldEdit>(bytes)
        .ok()?
        .recipe
        .exposure_ev;
    (ev != 0.0 && (-5.0..=5.0).contains(&ev)).then_some(ev)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_offer_a_known_exposure_for_the_recorded_photo() {
        let mut legacy = serde_json::json!({
            "version": 1, "process_version": 1,
            "updated_at": "2026-01-01T00:00:00Z",
            "app": {"name": "Extents", "version": "0.1.0"},
            "source": {"path_hint": "/set/Frame.ARW"},
            "recipe": {"exposure_ev": 1.25}
        });
        let check = |path: &str, edit: &serde_json::Value| {
            matching_exposure(Path::new(path), &serde_json::to_vec(edit).unwrap())
        };
        let photo = "/set/Frame.ARW";
        assert_eq!(check(photo, &legacy), Some(1.25));
        assert_eq!(check("/set/Frame.jpg", &legacy), None);
        assert_eq!(check("/other/Frame.ARW", &legacy), None);
        legacy["process_version"] = 3.into();
        assert_eq!(check(photo, &legacy), None);
        legacy["process_version"] = 1.into();
        legacy["recipe"]["temperature"] = 20.into();
        assert_eq!(check(photo, &legacy), None);
    }
}
