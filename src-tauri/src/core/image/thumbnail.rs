use image::image_dimensions;
use log::{error, info};
use std::path::PathBuf;
use tokio::sync::oneshot;

use crate::core::cache::generator::generate_thumbnail;
use crate::core::cache::manager::{CacheManager, CacheType};
use crate::core::cache::thumbnail_jobs::Request;

pub struct ThumbnailInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}

fn thumbnail_info(path: PathBuf) -> Result<ThumbnailInfo, String> {
    let (width, height) =
        image_dimensions(&path).map_err(|error| format!("Thumbnail dimensions error: {error}"))?;
    Ok(ThumbnailInfo {
        path,
        width,
        height,
    })
}

pub async fn get_or_create_thumbnail(
    cache_manager: &CacheManager,
    original_path: &str,
) -> Result<ThumbnailInfo, String> {
    let cache_path = cache_manager.get_cache_path(original_path, CacheType::Thumbnail)?;
    let job = loop {
        if cache_path.exists() {
            info!("[thumbnail] cache hit {}", original_path);
            return thumbnail_info(cache_path);
        }

        match cache_manager.thumbnail_jobs.request(&cache_path)? {
            Request::Start(job) => break job,
            Request::Wait(mut done) => {
                info!("[thumbnail] wait inflight {}", original_path);
                // Closure also wakes waiters when prefetch skips a RAW decode.
                let _ = done.changed().await;
            }
        }
    };

    let owned_path = original_path.to_owned();
    let (transmitter, receiver) = oneshot::channel();
    cache_manager.thumbnail_pool().spawn(move || {
        let result = (|| {
            // Another writer may have finished just before we claimed the job.
            if !cache_path.exists() {
                info!("[thumbnail] generate {}", owned_path);
                generate_thumbnail(&owned_path, &cache_path).map_err(|error| error.to_string())?;
            }
            thumbnail_info(cache_path)
        })();

        drop(job);
        if transmitter.send(result).is_err() {
            error!(
                "Unable to send thumbnail generation result for {}",
                owned_path
            );
        }
    });

    receiver
        .await
        .map_err(|error| format!("Thumbnail generation cancelled: {error}"))?
}
