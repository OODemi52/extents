use ignore::WalkBuilder;
use rayon::ThreadPool;
use rayon::ThreadPoolBuilder;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tauri::Manager;
use tokio::sync::{watch, Semaphore};

use crate::core::image::is_supported_raw_extension;

#[derive(Clone, Copy, Deserialize)]
pub enum CacheType {
    Thumbnail,
    Preview,
    All,
}

impl CacheType {
    pub fn sub_directory(&self) -> &'static str {
        match self {
            CacheType::Thumbnail => "thumbnails",
            CacheType::Preview => "previews",
            CacheType::All => "",
        }
    }
}

pub struct CacheManager {
    pub base_cache_path: PathBuf,
    thumbnail_pool: Arc<ThreadPool>,
    preview_pool: Arc<ThreadPool>,
    metadata_pool: Arc<ThreadPool>,
    inflight_thumbnail_generation_map: Arc<Mutex<HashMap<PathBuf, watch::Sender<bool>>>>,
    raw_prefetch_limiter: Arc<Semaphore>,
}

impl CacheManager {
    pub fn new(app_handle: &tauri::AppHandle) -> Self {
        let base_cache_path = app_handle
            .path()
            .app_cache_dir()
            .expect("App cache directory not found");

        let generated_image_pool_size = std::thread::available_parallelism()
            .map(|nonzero_value| (nonzero_value.get() * 3 / 4).max(2).min(8))
            .unwrap_or(4);

        let metadata_pool_size = (generated_image_pool_size / 2).max(1).min(2);

        let thumbnail_pool = ThreadPoolBuilder::new()
            .thread_name(|index| format!("thumbnail-{}", index))
            .num_threads(generated_image_pool_size)
            .build()
            .unwrap_or_else(|_| {
                ThreadPoolBuilder::new()
                    .build()
                    .expect("Failed to build thread pool")
            });

        let preview_pool = ThreadPoolBuilder::new()
            .thread_name(|index| format!("preview-{}", index))
            .num_threads(generated_image_pool_size)
            .build()
            .unwrap_or_else(|_| {
                ThreadPoolBuilder::new()
                    .build()
                    .expect("Failed to build thread pool")
            });

        let metadata_pool = ThreadPoolBuilder::new()
            .thread_name(|index| format!("metadata-{}", index))
            .num_threads(metadata_pool_size)
            .build()
            .unwrap_or_else(|_| {
                ThreadPoolBuilder::new()
                    .build()
                    .expect("Failed to build thread pool")
            });

        Self {
            base_cache_path,
            thumbnail_pool: Arc::new(thumbnail_pool),
            preview_pool: Arc::new(preview_pool),
            metadata_pool: Arc::new(metadata_pool),
            inflight_thumbnail_generation_map: Arc::new(Mutex::new(HashMap::new())),
            raw_prefetch_limiter: Arc::new(Semaphore::new(
                std::thread::available_parallelism()
                    .map(|count| (count.get() / 4).max(1).min(2))
                    .unwrap_or(1),
            )),
        }
    }

    pub fn get_cache_path(
        &self,
        original_path: &str,
        cache_type: CacheType,
    ) -> Result<PathBuf, String> {
        let path = Path::new(original_path);

        let metadata = match fs::metadata(path)
            .map_err(|error| format!("Failed to get metadata for {}: {}", original_path, error))
        {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        let modification_time = match metadata.modified().map_err(|error| {
            format!(
                "File system doesn't support modification time for {}: {}",
                original_path, error
            )
        }) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        let modified = match modification_time
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|error| format!("System time is before UNIX EPOCH: {}", error))
        {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        };

        let cache_dir = self.base_cache_path.join(cache_type.sub_directory());
        fs::create_dir_all(&cache_dir).map_err(|error| error.to_string())?;
        Ok(cache_dir.join(cache_filename(original_path, modified, metadata.len())))
    }

    pub fn thumbnail_pool(&self) -> Arc<ThreadPool> {
        Arc::clone(&self.thumbnail_pool)
    }

    pub fn preview_pool(&self) -> Arc<ThreadPool> {
        Arc::clone(&self.preview_pool)
    }

    pub fn metadata_pool(&self) -> Arc<ThreadPool> {
        Arc::clone(&self.metadata_pool)
    }

    pub fn inflight_thumbnail_generation_map(
        &self,
    ) -> Arc<Mutex<HashMap<PathBuf, watch::Sender<bool>>>> {
        Arc::clone(&self.inflight_thumbnail_generation_map)
    }

    pub fn raw_prefetch_limiter(&self) -> Arc<Semaphore> {
        Arc::clone(&self.raw_prefetch_limiter)
    }

    pub async fn get_cache_size(&self, cache_type: CacheType) -> Result<u64, String> {
        let path = match cache_type {
            CacheType::All => self.base_cache_path.clone(),
            _ => self.base_cache_path.join(cache_type.sub_directory()),
        };

        match tauri::async_runtime::spawn_blocking(move || {
            if !path.exists() {
                return Ok(0);
            }
            let total_size = WalkBuilder::new(path)
                .build()
                .into_iter()
                .filter_map(Result::ok)
                .filter(|entry| {
                    entry
                        .file_type()
                        .map_or(false, |file_type| file_type.is_file())
                })
                .filter(|entry| {
                    entry
                        .path()
                        .extension()
                        .and_then(|os_string| os_string.to_str())
                        == Some("jpg")
                })
                .filter_map(|entry| entry.metadata().ok())
                .map(|metadata| metadata.len())
                .sum();
            Ok(total_size)
        })
        .await
        .map_err(|error| error.to_string())
        {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    }

    pub async fn clear_cache(&self, cache_type: CacheType) -> Result<(), String> {
        let path_to_clear = match cache_type {
            CacheType::All => self.base_cache_path.clone(),
            _ => self.base_cache_path.join(cache_type.sub_directory()),
        };

        match tauri::async_runtime::spawn_blocking(move || {
            if !path_to_clear.exists() {
                return Ok(());
            }

            if let Err(error) = fs::remove_dir_all(&path_to_clear) {
                return Err(format!("Failed to clear cache: {}", error));
            }

            if let Err(error) = fs::create_dir_all(&path_to_clear) {
                return Err(format!("Failed to recreate cache directory: {}", error));
            }

            Ok(())
        })
        .await
        .map_err(|error| error.to_string())
        {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    }
}

fn cache_filename(path: &str, modified: Duration, byte_length: u64) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(path.as_bytes());
    hasher.update(&modified.as_secs().to_le_bytes());
    if is_supported_raw_extension(path) {
        hasher.update(b"raw-camera-preview-v1");
    } else {
        hasher.update(b"raster-srgb-v1");
    }
    hasher.update(&modified.subsec_nanos().to_le_bytes());
    hasher.update(&byte_length.to_le_bytes());
    format!("{}.jpg", hasher.finalize().to_hex())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_images_invalidate_legacy_and_same_second_cache_entries() {
        let modified = Duration::new(42, 110);
        let legacy = |path: &str| {
            let mut hash = blake3::Hasher::new();
            hash.update(path.as_bytes());
            hash.update(&modified.as_secs().to_le_bytes());
            format!("{}.jpg", hash.finalize().to_hex())
        };
        let current = cache_filename("source.JPG", modified, 123);
        assert_ne!(current, legacy("source.JPG"));
        assert_ne!(current, cache_filename("source.JPG", modified, 124));
        assert_ne!(
            current,
            cache_filename("source.JPG", Duration::new(42, 120), 123)
        );
        let canon = cache_filename("source.CR3", modified, 123);
        assert_ne!(canon, cache_filename("source.CR3", modified, 124));
        assert_ne!(
            canon,
            cache_filename("source.CR3", Duration::new(42, 120), 123)
        );
        assert_ne!(
            legacy("source.CR3"),
            cache_filename("source.CR3", modified, 123)
        );
    }
}
