//! Serialize Extents writers on a read-only handle to the photo. The OS
//! releases the lock on exit, even if a writer leaves a staging file behind.
use super::{invalid, EditRevision, SidecarError};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub(super) fn fingerprint(path: &Path) -> Result<String, SidecarError> {
    fingerprint_file(path, &open_photo(path)?)
}

fn open_photo(path: &Path) -> Result<File, SidecarError> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ keeps the source from being replaced during the read.
        options.share_mode(1);
    }
    options
        .open(path)
        .map_err(|source| SidecarError::ReadFailed {
            path: path.into(),
            source,
        })
}

fn fingerprint_file(path: &Path, file: &File) -> Result<String, SidecarError> {
    let read = |source| SidecarError::ReadFailed {
        path: path.into(),
        source,
    };
    if !file.metadata().map_err(read)?.is_file() {
        return Err(invalid(path, "expected a regular photograph"));
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(file).map_err(read)?;
    Ok(hasher.finalize().to_hex().to_string())
}

pub(super) fn document(path: &Path) -> Result<Option<Vec<u8>>, SidecarError> {
    const LIMIT: u64 = 1024 * 1024;
    let read = |source| SidecarError::ReadFailed {
        path: path.into(),
        source,
    };
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(read(e)),
        Ok(meta) if !meta.is_file() => return Err(invalid(path, "expected a regular edit file")),
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(read)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid(path, "edit file exceeds 1 MiB"));
    }
    Ok(Some(bytes))
}

struct StagingPath(Option<PathBuf>);

impl Drop for StagingPath {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

// A crashed process can leave a partial file. Never reuse or delete it, even
// if its PID has been recycled. Only our own successful create_new is ours.
fn stage(file: &Path) -> Result<(PathBuf, File), SidecarError> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = file.with_file_name(format!(".extents-{}-{id}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(handle) => return Ok((path, handle)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => return Err(SidecarError::WriteFailed { path, source }),
        }
    }
}

pub(super) fn publish(
    source: &Path,
    file: &Path,
    expected: &EditRevision,
    bytes: &[u8],
    retained: Option<&super::RetainedPhoto>,
) -> Result<EditRevision, SidecarError> {
    #[cfg(not(unix))]
    let _ = retained;
    let (tmp, staged) = stage(file)?;
    let mut cleanup = StagingPath(Some(tmp.clone()));
    let write = |source| SidecarError::WriteFailed {
        path: tmp.clone(),
        source,
    };
    let mut staged = staged;
    staged.write_all(bytes).map_err(write)?;
    staged.sync_all().map_err(write)?;
    drop(staged);

    // The photo exists even before the first sidecar and, unlike the sidecar,
    // is never replaced by an Extents save. Keep the handle through rename.
    let photo = open_photo(source)?;
    match photo.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(invalid(
                file,
                "another writer is saving this photo. Retry the save.",
            ));
        }
        Err(TryLockError::Error(source)) => {
            return Err(SidecarError::WriteFailed {
                path: file.into(),
                source,
            });
        }
    }
    // Windows locks can exclude other readers. Hash through the locked handle.
    if fingerprint_file(source, &photo)? != expected.source {
        return Err(invalid(
            source,
            "photo changed while editing. Reopen it before saving.",
        ));
    }
    let current = document(file)?;
    if current.as_deref().map(digest) != expected.document {
        return Err(invalid(
            file,
            "another editor changed this photo's edits. Your draft was kept.",
        ));
    }
    #[cfg(unix)]
    {
        // An advisory lock follows an inode, even if the path was replaced.
        use std::os::unix::fs::MetadataExt;
        let read = |error| SidecarError::ReadFailed {
            path: source.into(),
            source: error,
        };
        let locked = photo.metadata().map_err(read)?;
        // Staging can take long enough for even a byte-identical copy to
        // replace the original before we open the lock. Compare that handle
        // to the selection as well as to the file currently at this path.
        if let Some(original) = retained {
            if !original.matches(&locked) || source.canonicalize().map_err(read)? != source {
                return Err(invalid(
                    source,
                    "photo replaced while saving. Reopen it before saving.",
                ));
            }
        }
        let latest = fs::metadata(source).map_err(read)?;
        if (locked.dev(), locked.ino()) != (latest.dev(), latest.ino()) {
            return Err(invalid(
                source,
                "photo replaced while saving. Reopen it before saving.",
            ));
        }
    }
    fs::rename(&tmp, file).map_err(|source| SidecarError::RenameFailed {
        from: tmp.clone(),
        to: file.into(),
        source,
    })?;
    cleanup.0 = None;
    Ok(EditRevision {
        source: expected.source.clone(),
        document: Some(digest(bytes)),
    })
}
