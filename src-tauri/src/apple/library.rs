//! File URLs are introduced by the native file picker or a user drop. Other commands
//! operate on issued identifiers. No edit request takes a caller-supplied write path.
use super::lock;
use crate::core::{
    cache::manager::file_identity,
    db::{
        annotations::{self, AnnotationEntry},
        connection::DbConnection,
    },
    image::is_supported_raw_extension,
    sidecar::sidecar_path_for_image,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

pub(super) const MAX_SELECTION: usize = 10_000;
const MAX_PHOTOS: usize = 100_000;
const MAX_ENTRIES: usize = 1_000_000;

#[derive(Serialize)]
pub struct Photo {
    id: u64,
    path: String,
    size: u64,
    modified: u64,
    rating: i64,
    flag: String,
    edited: bool,
}

#[derive(Default)]
pub struct Library {
    next_id: u64,
    ids: HashMap<Arc<str>, u64>,
    paths: HashMap<u64, (Arc<str>, Stamp)>,
}

// Distinguish replacements without decoding or hashing an entire folder on import.
#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    bytes: u64,
    modified: Option<std::time::SystemTime>,
    identity: [u8; 32],
}

impl Stamp {
    fn read(meta: &fs::Metadata) -> Self {
        Self {
            bytes: meta.len(),
            modified: meta.modified().ok(),
            identity: file_identity(meta),
        }
    }
}

fn supported(path: &str) -> bool {
    is_supported_raw_extension(path)
        || matches!(
            Path::new(path)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp"
        )
}

impl Library {
    fn insert(&mut self, path: &str, stamp: Stamp) -> Result<u64> {
        if let Some(&id) = self.ids.get(path) {
            if self.paths.get(&id).is_some_and(|entry| entry.1 == stamp) {
                return Ok(id);
            }
            self.paths.remove(&id);
        }
        let path = Arc::<str>::from(path);
        self.next_id = self
            .next_id
            .checked_add(1)
            .context("Photo ID limit reached.")?;
        self.paths.insert(self.next_id, (path.clone(), stamp));
        self.ids.insert(path, self.next_id);
        Ok(self.next_id)
    }
}

pub fn path(library: &Mutex<Library>, id: u64) -> Result<String> {
    let (path, stamp) = lock(library)?
        .paths
        .get(&id)
        .cloned()
        .context("Unknown photograph.")?;
    let meta = fs::symlink_metadata(path.as_ref())?;
    ensure!(
        meta.is_file() && Stamp::read(&meta) == stamp,
        "This photograph changed. Reopen it before continuing."
    );
    Ok(path.to_string())
}

pub fn import(
    library: &Mutex<Library>,
    db: &DbConnection,
    urls: Vec<String>,
    recursive: bool,
) -> Result<Vec<Photo>> {
    ensure!(
        (1..=MAX_SELECTION).contains(&urls.len()),
        "Choose files or a folder."
    );
    ensure!(
        urls.iter()
            .all(|raw| Path::new(raw).is_absolute() && !raw.contains('\0')),
        "Only absolute local paths are supported."
    );
    let mut roots = BTreeSet::new();
    for raw in urls {
        let url = Path::new(&raw);
        ensure!(
            !url.symlink_metadata()?.is_symlink(),
            "Choose the original photo or folder."
        );
        roots.insert(url.canonicalize()?);
    }
    let mut accepted = BTreeSet::new();
    let mut visited = 0;
    for root in roots {
        if root.is_file() {
            if let Some(path) = root.to_str().filter(|s| supported(s)) {
                accepted.insert(path.to_owned());
                ensure!(accepted.len() <= MAX_PHOTOS, "Choose a smaller library.");
            }
        } else if root.is_dir() {
            let mut walk = ignore::WalkBuilder::new(root);
            walk.follow_links(false)
                .standard_filters(false)
                .hidden(true)
                .max_depth(Some(if recursive { 64 } else { 1 }));
            for entry in walk.build() {
                visited += 1;
                ensure!(visited <= MAX_ENTRIES, "Choose a smaller folder.");
                let Ok(entry) = entry else { continue };
                if !entry.file_type().is_some_and(|f| f.is_file()) {
                    continue;
                }
                if let Some(s) = entry.path().to_str().filter(|s| supported(s)) {
                    accepted.insert(s.to_owned());
                    ensure!(accepted.len() <= MAX_PHOTOS, "Choose a smaller library.");
                }
            }
        }
    }
    ensure!(!accepted.is_empty(), "No supported photographs were found.");
    let paths = accepted.into_iter().collect::<Vec<_>>();
    let mut metadata = HashMap::new();
    {
        let conn = lock(&db.connection)?;
        for batch in paths.chunks(400) {
            for a in annotations::get_annotation_values(&conn, batch).map_err(|e| anyhow!("{e}"))? {
                metadata.insert(a.file_path, (a.rating, a.flag));
            }
        }
    }
    let mut photos = Vec::with_capacity(paths.len());
    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|t| t.as_secs())
            .unwrap_or(0);
        let (rating, flag) = metadata.remove(&path).unwrap_or((0, "unflagged".into()));
        photos.push(Photo {
            id: lock(library)?.insert(&path, Stamp::read(&meta))?,
            size: meta.len(),
            modified,
            rating,
            flag,
            edited: sidecar_path_for_image(&path)?.is_file(),
            path,
        });
    }
    ensure!(!photos.is_empty(), "The photos are no longer available.");
    Ok(photos)
}

pub fn annotate(
    lib: &Mutex<Library>,
    db: &DbConnection,
    ids: Vec<u64>,
    rating: Option<i64>,
    flag: Option<String>,
) -> Result<()> {
    ensure!(
        (1..=MAX_SELECTION).contains(&ids.len()),
        "Invalid selection."
    );
    let paths = ids
        .into_iter()
        .map(|id| path(lib, id))
        .collect::<Result<Vec<_>>>()?;
    let mut connection = lock(&db.connection)?;
    match (rating, flag) {
        (Some(value @ 0..=5), None) => {
            let entries = paths
                .into_iter()
                .map(|path| AnnotationEntry { path, value })
                .collect::<Vec<_>>();
            annotations::set_rating_values(&mut connection, &entries)
        }
        (None, Some(s)) if matches!(s.as_str(), "unflagged" | "picked" | "rejected") => {
            let entries = paths
                .into_iter()
                .map(|path| AnnotationEntry {
                    path,
                    value: s.clone(),
                })
                .collect::<Vec<_>>();
            annotations::set_flag_values(&mut connection, &entries)
        }
        _ => bail!("Invalid rating or flag."),
    }
    .map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn database() -> DbConnection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        annotations::init_annotations_table(&conn).unwrap();
        DbConnection {
            connection: Arc::new(Mutex::new(conn)),
        }
    }

    #[test]
    fn invalid_selections_issue_no_ids() {
        let db = database();
        let library = Mutex::new(Library::default());
        for urls in [
            vec![],
            vec!["../frame.jpg".into()],
            vec!["/bad\0path".into()],
            vec!["relative".into(); MAX_SELECTION + 1],
        ] {
            assert!(import(&library, &db, urls, false).is_err());
        }
        assert!(path(&library, 0).is_err());
        assert!(path(&library, u64::MAX).is_err());
        assert!(library.lock().unwrap().paths.is_empty());
    }

    fn with_folder(test: impl FnOnce(&Path)) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let root = std::env::temp_dir().join(format!(
            "extents-library-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        test(&root.canonicalize().unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn recursive_import_deduplicates_selections_and_skips_links() {
        use std::os::unix::fs::symlink;
        with_folder(|root| {
            let db = database();
            let library = Mutex::new(Library::default());
            let folder = root.join("selected");
            fs::create_dir_all(folder.join("child")).unwrap();
            fs::write(folder.join("first.jpg"), b"frame").unwrap();
            fs::write(folder.join("child/second.png"), b"frame").unwrap();
            fs::write(root.join("outside.jpg"), b"outside").unwrap();
            let alias = folder.join("linked.jpg");
            symlink(root.join("outside.jpg"), &alias).unwrap();
            symlink(root, folder.join("loop")).unwrap();
            assert!(import(&library, &db, vec![alias.to_str().unwrap().into()], false).is_err());
            let selected = folder.to_str().unwrap().to_owned();
            let flat = import(&library, &db, vec![selected.clone()], false).unwrap();
            assert_eq!(flat.len(), 1);
            let all = import(
                &library,
                &db,
                vec![selected.clone(), selected, flat[0].path.clone()],
                true,
            )
            .unwrap();
            assert_eq!(all.len(), 2);
            assert!(all.iter().any(|photo| photo.id == flat[0].id));
            assert!(all.iter().all(
                |photo| photo.path.ends_with("first.jpg") || photo.path.ends_with("second.png")
            ));
        });
    }

    #[test]
    fn late_results_and_annotations_cannot_follow_a_replaced_file() {
        with_folder(|root| {
            let db = database();
            let library = Mutex::new(Library::default());
            let original = root.join("capture.png");
            fs::write(&original, b"original").unwrap();
            fs::write(root.join("another.jpg"), b"another").unwrap();
            let open =
                || import(&library, &db, vec![root.to_str().unwrap().into()], false).unwrap();
            let photos = open();
            let (other, id) = (photos[0].id, photos[1].id);
            assert_eq!(path(&library, id).unwrap(), original.to_str().unwrap());
            use crate::core::cache::manager::{CacheManager, CacheType};
            let cache = CacheManager::at(root.join("derived"));
            let paths = || {
                [CacheType::Thumbnail, CacheType::Preview].map(|kind| {
                    cache
                        .get_cache_path(original.to_str().unwrap(), kind)
                        .unwrap()
                })
            };
            let old_keys = paths();
            assert_eq!(paths(), old_keys);
            let replacement = root.join("replacement");
            fs::write(&replacement, b"replaced").unwrap();
            #[cfg(unix)]
            fs::File::open(&replacement)
                .unwrap()
                .set_modified(original.metadata().unwrap().modified().unwrap())
                .unwrap();
            fs::rename(replacement, &original).unwrap();
            assert!(old_keys.iter().zip(paths()).all(|(old, new)| old != &new));
            assert!(path(&library, id).is_err());
            assert!(annotate(&library, &db, vec![other, id], Some(4), None).is_err());
            let next = open();
            assert_eq!(next[0].id, other);
            assert_eq!(next[0].rating, 0);
            assert_ne!(next[1].id, id);
            assert!(path(&library, id).is_err());
            annotate(&library, &db, vec![next[1].id], Some(3), None).unwrap();
            assert_eq!(open()[1].rating, 3);
        });
    }
}
