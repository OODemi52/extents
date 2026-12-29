//! Conditional publication of small edit documents. The temp file is both
//! the staging area and an exclusive reservation shared by Extents writers.
use super::{invalid, EditRevision, SidecarError};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

pub(super) fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub(super) fn fingerprint(path: &Path) -> Result<String, SidecarError> {
    let read = |source| SidecarError::ReadFailed {
        path: path.into(),
        source,
    };
    let file = File::open(path).map_err(read)?;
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

struct Reservation<'a>(Option<&'a Path>);

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        // Only constructed after create_new succeeded. Leave a competing
        // writer's reservation (or a file left by a crash) alone.
        if let Some(path) = self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

pub(super) fn publish(
    source: &Path,
    file: &Path,
    expected: &EditRevision,
    bytes: &[u8],
) -> Result<EditRevision, SidecarError> {
    let tmp = file.with_file_name(format!(
        ".{}.tmp",
        file.file_name().unwrap_or_default().to_string_lossy()
    ));
    let write = |source| SidecarError::WriteFailed {
        path: tmp.clone(),
        source,
    };
    let staged = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(write)?;
    let mut reservation = Reservation(Some(&tmp));
    let mut staged = staged;
    staged.write_all(bytes).map_err(write)?;
    staged.sync_all().map_err(write)?;
    drop(staged);

    // Read after acquiring the reservation and after the slow temp-file sync.
    // File sizes and mtimes alone miss replacements made in place.
    if fingerprint(source)? != expected.source {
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
    fs::rename(&tmp, file).map_err(|source| SidecarError::RenameFailed {
        from: tmp.clone(),
        to: file.into(),
        source,
    })?;
    // The name is available to the next writer immediately after the rename.
    // Disarm cleanup so it cannot unlink the next reservation.
    reservation.0 = None;
    Ok(EditRevision {
        source: expected.source.clone(),
        document: Some(digest(bytes)),
    })
}
