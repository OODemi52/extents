use std::path::PathBuf;

use image::ImageReader;
use log::error;
use serde::Serialize;
use tauri::Manager;

use crate::core::cache::manager::{CacheManager, CacheType};
use crate::core::image::{
    compute_histogram, get_or_create_preview, get_or_create_thumbnail, Histogram, PreviewInfo,
};

#[tauri::command]
pub async fn get_thumbnail(path: String, app_handle: tauri::AppHandle) -> Result<String, String> {
    let cache_manager = app_handle.state::<CacheManager>();

    let thumbnail = match get_or_create_thumbnail(&cache_manager, &path).await {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(thumbnail.path.to_string_lossy().into_owned())
}

#[derive(Serialize)]
pub struct PreviewResponse {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

#[tauri::command]
pub async fn prepare_preview(
    path: String,
    app_handle: tauri::AppHandle,
) -> Result<PreviewResponse, String> {
    let cache_manager = app_handle.state::<CacheManager>();
    let PreviewInfo {
        path: cached,
        width,
        height,
    } = match get_or_create_preview(&cache_manager, &path).await {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(PreviewResponse {
        path: cached.to_string_lossy().into_owned(),
        width,
        height,
    })
}

#[tauri::command]
pub async fn get_histogram(
    path: String,
    app_handle: tauri::AppHandle,
) -> Result<Histogram, String> {
    let cache_manager = app_handle.state::<CacheManager>();
    let PreviewInfo { path: cached, .. } = match get_or_create_preview(&cache_manager, &path).await
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let image = match match ImageReader::open(&cached)
        .map_err(|error| format!("Failed to open preview: {}", error))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    }
    .decode()
    .map_err(|error| format!("Failed to decode preview: {}", error))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    }
    .to_rgba8();

    Ok(compute_histogram(&image))
}

#[tauri::command]
pub fn prefetch_thumbnails(paths: Vec<String>, app_handle: tauri::AppHandle) -> Result<(), String> {
    let cache_manager = app_handle.state::<CacheManager>();

    let base_cache_path = cache_manager.base_cache_path.clone();
    let thumbnail_pool = cache_manager.thumbnail_pool();
    let inflight_thumbnail_generation_map = cache_manager.inflight_thumbnail_generation_map();
    let raw_prefetch_limiter = cache_manager.raw_prefetch_limiter();

    let cache_subdirectory = base_cache_path.join(CacheType::Thumbnail.sub_directory());

    std::thread::spawn(move || {
        thumbnail_pool.install(|| {
            use rayon::prelude::*;
            use tokio::sync::watch;

            paths.par_iter().for_each(|path| {
                let raw_prefetch_limiter = raw_prefetch_limiter.clone();
                match get_cache_path_direct(path, &cache_subdirectory) {
                    Ok(cache_path) => {
                        if !cache_path.exists() {
                            let inflight_sender = {
                                let mut map = match inflight_thumbnail_generation_map.lock() {
                                    Ok(guard) => guard,
                                    Err(_) => {
                                        error!("Failed to lock inflight thumbnail map");
                                        return;
                                    }
                                };

                                if map.contains_key(&cache_path) {
                                    return;
                                }

                                let (sender, _receiver) = watch::channel(false);
                                map.insert(cache_path.clone(), sender.clone());
                                sender
                            };

                            if let Err(error) =
                                crate::core::cache::generator::generate_thumbnail_prefetch(
                                    path,
                                    &cache_path,
                                    raw_prefetch_limiter,
                                )
                            {
                                error!("Prefetch failed for {}: {}", path, error);
                            }

                            let _ = inflight_sender.send(true);

                            if let Ok(mut map) = inflight_thumbnail_generation_map.lock() {
                                map.remove(&cache_path);
                            }
                        }
                    }
                    Err(error) => {
                        error!("Failed to get cache path for {}: {}", path, error);
                    }
                }
            });
        });
    });

    Ok(())
}

fn get_cache_path_direct(
    original_path: &str,
    cache_dir: &std::path::Path,
) -> Result<PathBuf, String> {
    use std::time::SystemTime;

    let path = std::path::Path::new(original_path);

    let metadata = match std::fs::metadata(path)
        .map_err(|error| format!("Failed to get metadata: {}", error))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let modification_time = match metadata
        .modified()
        .map_err(|error| format!("File system doesn't support modification time: {}", error))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let modification_time_secs = match modification_time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|error| format!("System time error: {}", error))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    }
    .as_secs();

    let mut hasher = blake3::Hasher::new();

    hasher.update(original_path.as_bytes());
    hasher.update(&modification_time_secs.to_le_bytes());

    let hash = hasher.finalize();

    let cache_filename = format!("{}.jpg", hash.to_hex());

    Ok(cache_dir.join(cache_filename))
}
