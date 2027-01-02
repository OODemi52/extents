//! A decoded photo may outlive many reads of its small edit document.
//! Keep its source digest fixed. Every actual save still compares all bytes.
use super::{invalid, load_for_source, storage::fingerprint, Sidecar, SidecarError};
use std::fs::{self, Metadata};
use std::path::Path;

pub struct RetainedPhoto {
    path: String,
    #[cfg(unix)]
    initial: Metadata,
    source: String,
}

impl RetainedPhoto {
    pub fn open(path: &str) -> Result<Self, SidecarError> {
        let initial = metadata(path)?;
        if !initial.is_file() {
            return Err(invalid(Path::new(path), "expected a regular photograph"));
        }
        let photo = Self {
            path: path.to_owned(),
            #[cfg(unix)]
            initial,
            source: fingerprint(Path::new(path))?,
        };
        photo.check()?;
        Ok(photo)
    }

    /// Detect replacements as well as in-place changes with a restored mtime.
    /// Elsewhere, use the digest until an equivalent change stamp is available.
    pub fn check(&self) -> Result<(), SidecarError> {
        let path = Path::new(&self.path);
        #[cfg(unix)]
        let unchanged = self.matches(&metadata(&self.path)?);
        #[cfg(not(unix))]
        let unchanged = fingerprint(path)? == self.source;
        if !unchanged {
            return Err(invalid(
                path,
                "source image changed. Reopen it before rendering.",
            ));
        }
        Ok(())
    }

    #[cfg(unix)]
    pub(super) fn matches(&self, current: &Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;
        let stamp = |m: &Metadata| {
            (
                m.dev(),
                m.ino(),
                m.len(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec(),
            )
        };
        stamp(&self.initial) == stamp(current)
    }

    #[cfg(all(feature = "appkit", not(feature = "desktop")))]
    pub(crate) fn save_edits(
        &self,
        sidecar: &Sidecar,
    ) -> Result<super::EditRevision, SidecarError> {
        super::save_for_source(&self.path, sidecar, Some(self))
    }

    pub fn read_edits(&self) -> Result<Sidecar, SidecarError> {
        self.check()?;
        load_for_source(&self.path, self.source.clone())
    }
}

fn metadata(path: &str) -> Result<Metadata, SidecarError> {
    fs::metadata(path).map_err(|source| SidecarError::ReadFailed {
        path: path.into(),
        source,
    })
}
