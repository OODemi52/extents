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

    let thumbnail_pool = cache_manager.thumbnail_pool();
    let workers = cache_manager
        .thumbnail_jobs
        .enqueue(paths, thumbnail_pool.current_num_threads())?;

    for _ in 0..workers {
        let app = app_handle.clone();
        thumbnail_pool.spawn(move || {
            let cache = app.state::<CacheManager>();
            while let Some(path) = cache.thumbnail_jobs.next_prefetch() {
                if let Err(error) = prefetch_one(&cache, &path) {
                    error!("Prefetch failed for {}: {}", path, error);
                }
            }
        });
    }

    Ok(())
}

fn prefetch_one(cache: &CacheManager, path: &str) -> Result<(), String> {
    use crate::core::cache::{generator::generate_thumbnail_prefetch, thumbnail_jobs::Request};

    let cache_path = cache.get_cache_path(path, CacheType::Thumbnail)?;
    let Request::Start(_job) = cache.thumbnail_jobs.request(&cache_path)? else {
        return Ok(());
    };

    if cache_path.exists() {
        return Ok(());
    }
    generate_thumbnail_prefetch(path, &cache_path, cache.raw_prefetch_limiter())
        .map_err(|error| error.to_string())
}
