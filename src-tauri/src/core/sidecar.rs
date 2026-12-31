use crate::core::editing::{EditRecipe, ProcessVersion};
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt::{self, Display, Formatter};
mod legacy;
mod retained;
mod storage;
pub use retained::RetainedPhoto;
use std::io;
use std::path::{Path, PathBuf};
use storage::{document, fingerprint, publish};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

const SIDECAR_VERSION: u32 = 1;
const SIDECAR_EXTENSION: &str = "exts";

/// Snapshot of the actual source and sibling bytes seen by this editor.
/// A missing document differs from an existing document with neutral controls.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EditRevision {
    pub source: String,
    pub document: Option<String>,
}

/// Versioned app sidecar schema persisted next to an image file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sidecar {
    version: u32,
    process_version: ProcessVersion,
    updated_at: String,
    app: SidecarAppInfo,
    source: SidecarSourceInfo,
    recipe: EditRecipe,
    // Transport only. A file cannot assert its own revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<EditRevision>,
}

/// App metadata describing the build that wrote the sidecar file.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SidecarAppInfo {
    name: String,
    version: String,
}

/// Source-image information stored alongside the persisted recipe.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SidecarSourceInfo {
    path_hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blake3: Option<String>,
}

/// Errors that can occur when loading or saving Extents sidecar files.
#[derive(Debug)]
pub enum SidecarError {
    InvalidDocument {
        path: PathBuf,
        reason: String,
    },
    InvalidSourcePath {
        path: String,
        reason: String,
    },
    ReadFailed {
        path: PathBuf,
        source: io::Error,
    },
    ParseFailed {
        path: PathBuf,
        source: serde_json::Error,
    },
    SerializeFailed {
        path: PathBuf,
        reason: String,
    },
    WriteFailed {
        path: PathBuf,
        source: io::Error,
    },
    RenameFailed {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
}

impl Display for SidecarError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            SidecarError::InvalidDocument { path, reason } => {
                write!(f, "invalid sidecar {}: {}", path.display(), reason)
            }
            SidecarError::InvalidSourcePath { path, reason } => {
                write!(f, "invalid source path {}: {}", path, reason)
            }
            SidecarError::ReadFailed { path, source } => {
                write!(f, "failed to read sidecar {}: {}", path.display(), source)
            }
            SidecarError::ParseFailed { path, source } => {
                write!(f, "failed to parse sidecar {}: {}", path.display(), source)
            }
            SidecarError::SerializeFailed { path, reason } => {
                write!(
                    f,
                    "failed to serialize sidecar {}: {}",
                    path.display(),
                    reason
                )
            }
            SidecarError::WriteFailed { path, source } => {
                write!(f, "failed to write sidecar {}: {}", path.display(), source)
            }
            SidecarError::RenameFailed { from, to, source } => write!(
                f,
                "failed to rename sidecar temp file {} to {}: {}",
                from.display(),
                to.display(),
                source
            ),
        }
    }
}

impl Error for SidecarError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            SidecarError::InvalidDocument { .. } => None,
            SidecarError::InvalidSourcePath { .. } => None,
            SidecarError::ReadFailed { source, .. } => Some(source),
            SidecarError::ParseFailed { source, .. } => Some(source),
            SidecarError::SerializeFailed { .. } => None,
            SidecarError::WriteFailed { source, .. } => Some(source),
            SidecarError::RenameFailed { source, .. } => Some(source),
        }
    }
}

impl Sidecar {
    pub(crate) fn validate(&self, path: &str) -> Result<(), SidecarError> {
        let invalid = |reason| SidecarError::InvalidDocument {
            path: PathBuf::from(path),
            reason,
        };
        if self.version != SIDECAR_VERSION {
            return Err(invalid(format!(
                "unsupported sidecar schema version {}",
                self.version
            )));
        }
        self.recipe
            .validate()
            .map_err(|error| invalid(error.to_string()))
    }

    /// Returns the persisted edit recipe embedded in this sidecar document.
    pub fn recipe(&self) -> &EditRecipe {
        &self.recipe
    }

    pub fn process_version(&self) -> ProcessVersion {
        self.process_version
    }

    /// Switches the processing math only when the caller explicitly requests it.
    pub fn set_process_version(&mut self, version: ProcessVersion) {
        self.process_version = version;
    }

    /// Replaces editing parameters while leaving save-managed metadata intact.
    pub fn set_recipe(&mut self, recipe: EditRecipe) -> anyhow::Result<()> {
        match recipe.validate() {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        self.recipe = recipe;
        Ok(())
    }

    /// Builds a persisted sidecar wrapper from an image path and in-memory recipe.
    fn from_recipe(image_path: &str, recipe: &EditRecipe) -> Result<Self, SidecarError> {
        let updated_at = match current_timestamp() {
            Ok(updated_at) => updated_at,
            Err(error) => return Err(error),
        };

        Ok(Self {
            version: SIDECAR_VERSION,
            process_version: ProcessVersion::default(),
            updated_at,
            app: SidecarAppInfo {
                name: env!("CARGO_PKG_NAME").to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            source: SidecarSourceInfo {
                path_hint: image_path.to_string(),
                blake3: None,
            },
            recipe: recipe.clone(),
            revision: None,
        })
    }

    pub fn revision(&self) -> Option<&EditRevision> {
        self.revision.as_ref()
    }

    #[cfg(all(feature = "appkit", not(feature = "desktop")))]
    pub(crate) fn accept_revision(&mut self, revision: EditRevision) {
        self.revision = Some(revision);
    }

    pub fn belongs_to(&self, path: &str) -> bool {
        self.source.path_hint == path
    }
}

fn invalid(path: &Path, reason: &str) -> SidecarError {
    SidecarError::InvalidDocument {
        path: path.into(),
        reason: reason.into(),
    }
}

/// Keep the entire filename. A RAW and a JPEG with a shared stem are two photos.
/// Never guess which photo should inherit an old experimental stem-only file.
pub fn sidecar_path_for_image(path: &str) -> Result<PathBuf, SidecarError> {
    let image = Path::new(path);
    if image.file_name().is_none()
        || image
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(SIDECAR_EXTENSION))
    {
        return Err(SidecarError::InvalidSourcePath {
            path: path.into(),
            reason: "expected an image file, not an edit file".into(),
        });
    }
    let mut name = image.as_os_str().to_owned();
    name.push(".exts");
    Ok(PathBuf::from(name))
}

pub fn load_sidecar(path: &str) -> Result<Sidecar, SidecarError> {
    load_for_source(path, fingerprint(Path::new(path))?)
}

fn load_for_source(path: &str, source: String) -> Result<Sidecar, SidecarError> {
    let file = sidecar_path_for_image(path)?;
    let bytes = document(&file)?;
    let mut sidecar = if let Some(data) = &bytes {
        let sidecar: Sidecar =
            serde_json::from_slice(data).map_err(|source| SidecarError::ParseFailed {
                path: file.clone(),
                source,
            })?;
        if let Err(error) = sidecar.validate(path) {
            return Err(error);
        }
        if sidecar.source.blake3.as_ref() != Some(&source) {
            return Err(invalid(&file, "photo changed since these edits were saved. Keep the existing edit file and reopen the original photo."));
        }
        sidecar
    } else {
        Sidecar::from_recipe(path, &EditRecipe::default())?
    };
    // A pair may be moved together. Never trust a serialized path as the write destination.
    sidecar.source.path_hint = path.into();
    sidecar.revision = Some(EditRevision {
        source,
        document: bytes.as_deref().map(storage::digest),
    });
    Ok(sidecar)
}

/// Only the editor which read this exact revision can replace it. Every
/// caller (desktop, CLI and agent) goes through the same conditional write.
pub fn save_sidecar(path: &str, sidecar: &Sidecar) -> Result<EditRevision, SidecarError> {
    save_for_source(path, sidecar, None)
}

fn save_for_source(
    path: &str,
    sidecar: &Sidecar,
    retained: Option<&RetainedPhoto>,
) -> Result<EditRevision, SidecarError> {
    sidecar.validate(path)?;
    let file = sidecar_path_for_image(path)?;
    if !sidecar.belongs_to(path) {
        return Err(invalid(&file, "this edit belongs to a different photo"));
    }
    let expected = sidecar
        .revision()
        .ok_or_else(|| invalid(&file, "missing edit revision. Reopen the photo."))?;
    let mut saved = Sidecar::from_recipe(path, &sidecar.recipe)?;
    saved.process_version = sidecar.process_version;
    saved.source.blake3 = Some(expected.source.clone());
    saved.source.path_hint = Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let bytes =
        serde_json::to_vec_pretty(&saved).map_err(|error| SidecarError::SerializeFailed {
            path: file.clone(),
            reason: error.to_string(),
        })?;
    publish(Path::new(path), &file, expected, &bytes, retained)
}

/// Returns the current UTC timestamp formatted as RFC 3339.
fn current_timestamp() -> Result<String, SidecarError> {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|error| SidecarError::SerializeFailed {
            path: PathBuf::from("<current-time>"),
            reason: format!("failed to format current timestamp: {}", error),
        })
}
