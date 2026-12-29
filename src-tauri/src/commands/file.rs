use anyhow::anyhow;
use base64::{engine::general_purpose, Engine as _};
use std::collections::HashSet;
use std::fs::DirEntry;
use std::path::PathBuf;
use tauri::Emitter;
use tauri::Manager;
use unicase::UniCase;

use crate::app::AppState;
use crate::core::cache::manager::CacheManager;
use crate::core::db::exif::refresh_exif_entries;

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FileMetadata {
    path: String,
    thumbnail_path: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    file_size: u64,
    file_name: String,
    edited: bool,
}

// Only count regular, full-filename siblings such as scene.CR3.exts. Reuse
// the directory listing so opening a folder never needs to read each recipe.
fn saved_images(entries: &[DirEntry]) -> HashSet<PathBuf> {
    entries
        .iter()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "exts" || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let image = path.with_extension("");
            is_valid_file(&image).then_some(image)
        })
        .collect()
}

fn is_valid_file(path: &PathBuf) -> bool {
    let file_name = path.file_name().and_then(|name| name.to_str());

    if file_name.is_some_and(|name| name.starts_with('.')) {
        return false;
    }

    if let Some(ext) = path.extension() {
        // At the moment, the supported file types are completely based on what types of files
        // the dnglabs/rawler supports for decoding. Later, I will most likely add custom support
        // for files that are not included here
        //
        // ***Note: Rawler supports .raw files, but to avoid false positives, they are not included
        // as a valid file type. Will add once I am able to implement better checks to avoid
        // false file type positives.
        match ext.to_string_lossy().to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "3fr" | "ari"
            | "arw" | "cr2" | "cr3" | "crm" | "crw" | "dcr" | "dcs" | "dng" | "erf" | "fff"
            | "iiq" | "kdc" | "mef" | "mos" | "mrw" | "nef" | "nrw" | "orf" | "ori" | "pef"
            | "qtk" | "raf" | "rw2" | "rwl" | "srw" | "x3f" => true,
            _ => false,
        }
    } else {
        false
    }
}

const SCAN_BATCH_SIZE: usize = 64;

#[tauri::command]
pub fn start_folder_scan(folder_path: String, app_handle: tauri::AppHandle) -> Result<(), String> {
    log::info!("Starting folder scan for {}", folder_path);
    let scan_path = PathBuf::from(&folder_path);

    if !scan_path.exists() {
        return Err(format!("Folder does not exist: {}", folder_path));
    }

    let emit_handle = app_handle.clone();
    let complete_handle = app_handle.clone();
    let error_handle = app_handle.clone();

    tauri::async_runtime::spawn(async move {
        let result = tauri::async_runtime::spawn_blocking(move || -> Result<(), anyhow::Error> {
            let mut valid_files: Vec<FileMetadata> = Vec::new();
            let mut exif_paths: Vec<String> = Vec::new();

            let all_files: Vec<_> = match std::fs::read_dir(&scan_path).map_err(|error| {
                anyhow!(
                    "Failed to read directory {}: {}",
                    scan_path.display(),
                    error
                )
            }) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default();

            let edited = saved_images(&all_files);
            for file in &all_files {
                let path = file.path();

                if !is_valid_file(&path) {
                    continue;
                }

                let file_name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();

                let file_size = file.metadata().map(|m| m.len()).unwrap_or(0);

                valid_files.push(FileMetadata {
                    path: path.to_string_lossy().to_string(),
                    thumbnail_path: None,
                    width: None,
                    height: None,
                    file_size,
                    file_name,
                    edited: edited.contains(&path),
                });

                exif_paths.push(path.to_string_lossy().to_string());
            }

            let total_file_count = valid_files.len();

            match emit_handle
                .emit("folder-total", total_file_count)
                .map_err(|e| anyhow::anyhow!(e.to_string()))
            {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };

            valid_files.sort_by(|a, b| UniCase::new(&a.file_name).cmp(&UniCase::new(&b.file_name)));

            for batch in valid_files.chunks(SCAN_BATCH_SIZE) {
                match emit_handle
                    .emit("folder-scan-batch", batch.to_vec())
                    .map_err(|e| anyhow!(e.to_string()))
                {
                    Ok(value) => value,
                    Err(error) => return Err(std::convert::From::from(error)),
                };
            }

            log::info!(
                "Folder scan complete for {} ({} images)",
                folder_path,
                total_file_count
            );

            if !exif_paths.is_empty() {
                let app_state = app_handle.state::<AppState>();
                let cache_manager = app_handle.state::<CacheManager>();
                let db = app_state.db.clone();

                let metadata_pool = cache_manager.metadata_pool();

                metadata_pool.spawn(move || {
                    if let Err(error) = refresh_exif_entries(&db, &exif_paths) {
                        log::warn!("[exif] prefetch failed: {}", error);
                    }
                });
            }

            Ok(())
        })
        .await;

        match result {
            Ok(Ok(())) => {
                complete_handle.emit("folder-scan-complete", ()).ok();
            }
            Ok(Err(err)) => {
                error_handle.emit("folder-scan-error", err.to_string()).ok();
            }
            Err(err) => {
                error_handle.emit("folder-scan-error", err.to_string()).ok();
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn get_file_metadata(folder_path: String) -> Vec<FileMetadata> {
    let Ok(paths) = std::fs::read_dir(folder_path) else {
        return Vec::new();
    };

    let entries: Vec<_> = paths.flatten().collect();
    let edited = saved_images(&entries);
    let mut files = vec![];

    for entry in entries {
        let path = entry.path();

        if is_valid_file(&path) {
            let file_name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();

            let metadata = match std::fs::metadata(&path) {
                Ok(md) => md,
                Err(_) => continue,
            };

            files.push(FileMetadata {
                path: path.to_string_lossy().to_string(),
                thumbnail_path: None,
                width: None,
                height: None,
                file_size: metadata.len(),
                file_name,
                edited: edited.contains(&path),
            });
        }
    }

    files
}

#[test]
fn scan_counts_only_full_filename_edit_files() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let folder = std::env::temp_dir().join(format!("extents-scan-{}-{id}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    for name in [
        "scene.CR3.exts",
        "scene.exts",
        ".scene.jpg.exts",
        "scene.jpg.exts.tmp",
    ] {
        fs::File::create(folder.join(name)).unwrap();
    }
    fs::create_dir(folder.join("scene.tif.exts")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("scene.CR3.exts", folder.join("scene.jpg.exts")).unwrap();
    let entries: Vec<_> = fs::read_dir(&folder).unwrap().map(Result::unwrap).collect();
    let images = saved_images(&entries);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(images, HashSet::from([folder.join("scene.CR3")]));
}

#[tauri::command]
pub fn get_file(image_path: String) -> Result<String, String> {
    let path = PathBuf::from(image_path);

    if !path.exists() {
        return Err("File does not exist".into());
    }

    match std::fs::read(&path) {
        Ok(data) => {
            let base64 = general_purpose::STANDARD.encode(&data);

            Ok(base64)
        }

        Err(e) => Err(format!("Failed to read image: {}", e)),
    }
}
