use crate::core::editing::{EditRecipe, ProcessVersion};
use crate::core::sidecar::Sidecar;

#[derive(Clone, Default)]
pub(super) struct RenderRecipe {
    pub recipe: EditRecipe,
    pub version: ProcessVersion,
}

impl From<&Sidecar> for RenderRecipe {
    fn from(sidecar: &Sidecar) -> Self {
        Self {
            recipe: sidecar.recipe().clone(),
            version: sidecar.process_version(),
        }
    }
}

/// The graph can still show the previous source while the next file decodes.
/// Keep edits with the selected path until that request has bound its own input.
#[derive(Default)]
pub(super) struct SourceRecipe {
    path: Option<String>,
    edits: Option<RenderRecipe>,
    has_input: bool,
}

impl SourceRecipe {
    pub(super) fn selected(&self, path: &str) -> bool {
        self.path.as_deref() == Some(path)
    }

    pub(super) fn select(&mut self, path: &str, edits: Option<&Sidecar>) {
        self.path = Some(path.to_owned());
        self.edits = edits.map(RenderRecipe::from);
        self.has_input = false;
    }

    pub(super) fn sync(&mut self, path: Option<&str>, edits: &Sidecar) -> bool {
        if self.path.is_none() || (path.is_some() && path != self.path.as_deref()) {
            return false;
        }
        self.edits = Some(RenderRecipe::from(edits));
        self.has_input
    }

    pub(super) fn bind_input(&mut self, saved: Option<&Sidecar>) -> RenderRecipe {
        self.has_input = true;
        if self.edits.is_none() {
            self.edits = saved.map(RenderRecipe::from);
        }
        self.edits.clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sidecar(version: u32, exposure: f32) -> Sidecar {
        serde_json::from_value(serde_json::json!({
            "version": 1, "process_version": version, "updated_at": "", "app": {"name":"Extents","version":"1"},
            "source": {"path_hint": "/former/location/old.cr3"}, "recipe": {"exposure_ev": exposure}
        })).unwrap()
    }

    #[test]
    fn only_the_requested_sources_latest_recipe_is_bound() {
        let mut selection = SourceRecipe::default();
        let legacy = sidecar(1, -3.0);
        selection.select("moved.cr3", None);
        assert!(!selection.sync(Some("previous.png"), &sidecar(3, 2.0)));
        let first = selection.bind_input(Some(&legacy));
        assert_eq!(first.recipe.exposure_ev, -3.0);
        assert_eq!(first.version, ProcessVersion::V2);
        selection.select("fresh.cr3", None);
        assert_eq!(selection.bind_input(None).recipe, EditRecipe::default());
        selection.select("moved.cr3", Some(&legacy));
        for exposure in [1.0, 2.0] {
            assert!(!selection.sync(Some("moved.cr3"), &sidecar(3, exposure)));
        }
        assert!(!selection.sync(Some("fresh.cr3"), &sidecar(3, -4.0)));
        let current = selection.bind_input(Some(&legacy));
        assert_eq!(current.recipe.exposure_ev, 2.0);
        assert_eq!(current.version, ProcessVersion::V3);
        assert!(selection.sync(Some("moved.cr3"), &sidecar(3, 0.5)));
        assert_eq!(selection.bind_input(None).recipe.exposure_ev, 0.5);
    }
}
