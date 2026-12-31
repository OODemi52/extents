//! One native Mac window, one GPU, one active versioned edit. Swift never owns
//! texture memory or supplies an edit destination. Only import accepts file URLs.
mod bridge;
mod document;
mod library;
mod request;

use self::{document::Document, library::Library};
use crate::{
    core::{cache::manager::CacheManager, db::connection::DbConnection},
    renderer::{RendererManager, RendererManagerHandle},
};
use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::runtime::Runtime;

pub struct WindowTarget {
    layer: *mut std::ffi::c_void,
    width: u32,
    height: u32,
}

impl WindowTarget {
    pub(crate) fn into_surface(
        self,
        instance: &wgpu::Instance,
    ) -> Result<([u32; 2], wgpu::Surface<'static>)> {
        let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(self.layer);
        // SAFETY: extents_start requires a valid CAMetalLayer, retained by
        // Engine for the lifetime of the process, including this surface.
        let surface = unsafe { instance.create_surface_unsafe(target) }?;
        Ok(([self.width, self.height], surface))
    }
}

const ID: &str = "local.extents.review.appkit";

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| anyhow!("Editor state could not be recovered. Reopen the application."))
}
fn native<T>(r: Result<T, String>) -> Result<T> {
    r.map_err(anyhow::Error::msg)
}
fn frame(width: u32, height: u32) -> Result<[u32; 2]> {
    // GpuContext requests the default device limits. Reject invalid sizes
    // before wgpu validates the layer configuration.
    let limit = wgpu::Limits::default().max_texture_dimension_2d.min(16384);
    ensure!(
        (1..=limit).contains(&width)
            && (1..=limit).contains(&height)
            && (width as u64) * height as u64 <= 67_108_864,
        "Invalid viewport."
    );
    Ok([width, height])
}

struct Editor {
    gpu: RendererManagerHandle,
    document: Mutex<Option<Document>>,
    /// Opening and publishing are mutually exclusive. Dragging never waits on this lock.
    publication: Mutex<()>,
    runtime: Runtime,
    cache: CacheManager,
    db: DbConnection,
    library: Mutex<Library>,
}

impl Editor {
    fn new(target: WindowTarget) -> Result<Self> {
        let cache = dirs::cache_dir().context("Missing user cache")?.join(ID);
        let db = DbConnection::init_db_connection(ID).map_err(|e| anyhow!("{e}"))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .max_blocking_threads(5)
            .build()?;
        let mut renderer = RendererManager::new();
        native(renderer.init_renderer(target))?;
        Ok(Self {
            gpu: Arc::new(Mutex::new(renderer)),
            document: Mutex::new(None),
            publication: Mutex::new(()),
            runtime,
            cache: CacheManager::at(cache),
            db,
            library: Mutex::default(),
        })
    }

    fn active<T>(&self, token: u64, f: impl FnOnce(&mut Document) -> Result<T>) -> Result<T> {
        let mut current = lock(&self.document)?;
        let doc = current.as_mut().context("Select a photograph first.")?;
        doc.owns(token)?;
        f(doc)
    }

    fn path(&self, id: u64) -> Result<String> {
        library::path(&self.library, id)
    }

    fn select(&self, id: u64, width: u32, height: u32) -> Result<Value> {
        let frame = frame(width, height)?;
        let _transaction = lock(&self.publication)?;
        let path = self.path(id)?;
        let mut candidate = Document::open(path, 0)?;
        // The file may have been replaced before Document captured its own stamp.
        self.path(id)?;
        let mut current = lock(&self.document)?;
        ensure!(
            !current.as_ref().is_some_and(Document::dirty),
            "Save the current photo before switching."
        );
        let mut gpu = lock(&self.gpu)?;
        candidate.unchanged()?;
        let token = native(gpu.load_image(
            &candidate.path,
            Some(&candidate.live),
            0.0,
            0.0,
            width as f32,
            height as f32,
        ))?;
        // Either texture can arrive before Swift sends the first view.
        native(gpu.present_stage(&candidate.path, token, frame, None, 0.97, [0.0; 2]))?;
        candidate.token = token;
        let reply = json!({
            "token": token,
            "recipe": candidate.live.recipe(),
            "legacy": candidate.live.legacy_exposure(),
            "edited": candidate.live.revision().is_some_and(|r| r.document.is_some())
        });
        *current = Some(candidate);
        Ok(reply)
    }

    fn save(&self, token: u64, serial: u64) -> Result<Value> {
        let _publication = lock(&self.publication)?;
        if let Some(write) = self.active(token, |doc| doc.pending(token, serial))? {
            let revision = write.commit()?;
            self.active(token, |doc| doc.complete(write, revision))?;
        }
        self.active(token, |doc| {
            Ok(json!({"dirty":doc.dirty(), "serial":doc.serial,
            "edited":doc.live.revision().is_some_and(|r| r.document.is_some())}))
        })
    }
}
