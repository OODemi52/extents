use super::{PresentationFrame, Viewport};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use log::{info, warn};
use tauri::WebviewWindow;

use super::image_load::{decode_input, FullImageInfo};
use super::inspection::{DisplayScope, DisplayScopeKind, GamutScope};
use super::processing_graph::PendingScope;
use super::renderer::Renderer;
use super::schedule::RenderState;
use crate::core::editing::{EditRecipe, ProcessVersion, WhiteBalance, WhiteBalanceInspection};
use crate::core::sidecar::Sidecar;

pub type RendererManagerHandle = Arc<Mutex<RendererManager>>;

fn cold_build_delay(last_resize: Option<Instant>, started: Instant, now: Instant) -> Duration {
    const QUIET: Duration = Duration::from_millis(80);
    const MAX_WAIT: Duration = Duration::from_secs(2);
    let Some(last) = last_resize else {
        return Duration::ZERO;
    };
    QUIET
        .saturating_sub(now.duration_since(last))
        .min(MAX_WAIT.saturating_sub(now.duration_since(started)))
}

/// Command-facing owner of the active renderer lifecycle.
///
/// The manager keeps the optional live renderer behind one boundary and
/// coordinates image request startup, viewport updates, render pacing, and
/// request-aware image loads.
pub struct RendererManager {
    renderer: Option<Renderer>,
    frame: Option<PresentationFrame>,
    last_resize: Option<Instant>,
}

impl RendererManager {
    /// Creates a renderer manager with no initialized renderer.
    pub fn new() -> Self {
        Self {
            renderer: None,
            frame: None,
            last_resize: None,
        }
    }

    /// Locks a shared renderer manager handle.
    pub fn lock(handle: &RendererManagerHandle) -> Result<MutexGuard<'_, RendererManager>, String> {
        match handle.lock() {
            Ok(manager) => Ok(manager),
            Err(error) => Err(format!("Renderer manager lock poisoned: {error}")),
        }
    }

    /// Presentation runs again on the next animation frame if a source upload owns the renderer.
    pub fn try_lock_frame(
        handle: &RendererManagerHandle,
    ) -> Result<Option<MutexGuard<'_, RendererManager>>, String> {
        match handle.try_lock() {
            Ok(manager) => Ok(Some(manager)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Poisoned(error)) => {
                Err(format!("Renderer manager lock poisoned: {error}"))
            }
        }
    }

    /// Initializes the live renderer for the current window.
    pub fn init_renderer(&mut self, window: WebviewWindow) -> Result<(), String> {
        if self.renderer.is_some() {
            warn!("Renderer already initialized.");
            return Ok(());
        }

        info!("Initializing renderer...");

        let mut renderer = match Renderer::new(window) {
            Ok(renderer) => renderer,
            Err(error) => return Err(error.to_string()),
        };

        if let Some(frame) = self.frame {
            renderer.set_frame_opening(frame);
        }
        renderer.render();

        self.renderer = Some(renderer);

        Ok(())
    }

    /// Updates the surface size when the window is resized.
    pub fn resize_surface(&mut self, width: u32, height: u32) {
        if let Some(renderer) = self.renderer.as_mut() {
            self.last_resize = Some(Instant::now());
            renderer.resize(width, height);
        }
    }

    /// Reserve a generation synchronously. Both proxy and full decoding are async.
    pub fn load_image(
        &mut self,
        path: &str,
        sidecar: Option<&Sidecar>,
        frame: PresentationFrame,
        viewport: Viewport,
        fit_scale: f32,
    ) -> Result<u64, String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("Renderer not initialized".to_string());
        };
        Ok(renderer.begin_image_request(path, sidecar, frame, viewport, fit_scale))
    }

    fn pending_renderer(&mut self, path: &str, request_id: u64) -> Result<&mut Renderer, String> {
        self.renderer
            .as_mut()
            .filter(|renderer| renderer.is_request_active(path, request_id))
            .ok_or_else(|| "Photo selection changed".to_owned())
    }

    /// Resolve the command only after the selected source has replaced its proxy.
    pub async fn start_full_image_load(
        handle: RendererManagerHandle,
        path: String,
        request_id: u64,
    ) -> Result<FullImageInfo, String> {
        // A started blocking decode cannot be aborted. Bound the working set and
        // skip superseded requests before starting the next expensive decode.
        static FULL_DECODE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _permit = FULL_DECODE
            .acquire()
            .await
            .map_err(|error| error.to_string())?;
        let texture_limit = Self::lock(&handle)?
            .pending_renderer(&path, request_id)?
            .texture_limit();
        let mut decoded = decode_input(path.clone(), true, texture_limit).await;
        if let Ok(image) = &decoded {
            let prepare = Self::lock(&handle)?
                .pending_renderer(&path, request_id)?
                .cold_development(&image.input);
            if let Some(prepare) = prepare {
                // Metal pipeline compilation holds the device lock needed by
                // surface.configure, even on a separate thread. Keep presenting
                // the preview during a drag. CPU decode and warm loads don't wait.
                let owner = handle.clone();
                let source = path.clone();
                let build = move || {
                    let started = Instant::now();
                    loop {
                        let Ok(mut manager) = Self::lock(&owner) else {
                            return;
                        };
                        let last = manager.last_resize;
                        let Ok(renderer) = manager.pending_renderer(&source, request_id) else {
                            return;
                        };
                        let delay = cold_build_delay(last, started, Instant::now());
                        if delay.is_zero() || !renderer.has_preview() {
                            break;
                        }
                        drop(manager);
                        std::thread::sleep(delay);
                    }
                    prepare();
                };
                if let Err(error) = tauri::async_runtime::spawn_blocking(build).await {
                    decoded = Err(format!("Could not prepare RAW development: {error}"));
                }
            }
        }
        // Selection may have changed during either decode or pipeline creation.
        // Only the current request can install a texture or clear a failed load.
        let mut manager = Self::lock(&handle)?;
        let renderer = manager.pending_renderer(&path, request_id)?;
        let result = decoded.and_then(|decoded| {
            let profile_fallback = decoded.input.development_source().profile_fallback();
            let dimensions = renderer.set_input(decoded, Some(&path))?;
            Ok(FullImageInfo {
                profile_fallback,
                dimensions,
            })
        });
        if result.is_err() {
            renderer.clear();
        }
        result
    }

    pub async fn swap_requested_texture(
        handle: RendererManagerHandle,
        source_path: String,
        path: String,
        request_id: u64,
    ) -> Result<[u32; 2], String> {
        let texture_limit = Self::lock(&handle)?
            .pending_renderer(&source_path, request_id)?
            .texture_limit();
        let decoded = decode_input(path, false, texture_limit).await?;
        let mut manager = Self::lock(&handle)?;
        manager
            .pending_renderer(&source_path, request_id)?
            .set_input(decoded, None)
    }

    /// Updates the logical interaction viewport and recalculates image placement.
    pub fn update_viewport(&mut self, x: f32, y: f32, width: f32, height: f32) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.update_proxy_viewport(x, y, width, height);
            renderer.update_vertices();
            renderer.render();
        }
    }

    /// Updates the user transform and renders immediately.
    pub fn update_transform(
        &mut self,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
        manual_size: Option<[u32; 2]>,
    ) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.update_transform(scale, offset_x, offset_y, manual_size);
            renderer.render();
        }
    }

    /// The layout observer may report the initial frame before the GPU is ready.
    pub fn set_frame_opening(&mut self, frame: PresentationFrame) {
        self.frame = Some(frame);
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_frame_opening(frame);
            renderer.render();
        }
    }

    pub fn set_clipping_preview(&mut self, shadows: bool, highlights: bool) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_clipping_preview(shadows, highlights);
        }
    }

    /// Returns whether the current render schedule allows a frame.
    pub fn should_render_frame(&self) -> bool {
        match self.renderer.as_ref() {
            Some(renderer) => renderer.should_render(),
            None => false,
        }
    }

    /// Renders one frame if the renderer is initialized.
    pub fn render_frame(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.render();
        }
    }

    /// Clears the active renderer image.
    pub fn clear_renderer(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear();
        }
    }

    /// Updates renderer pacing state.
    pub fn set_render_state(&mut self, render_state: RenderState) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_render_state(render_state);
        }
    }

    /// Hides the live image from the window while retaining all renderer resources.
    pub fn suspend_renderer_presentation(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            if renderer.set_presentation_suspended(true) {
                renderer.render();
            }
        }
    }

    /// Returns whether the caller needs to schedule a draw for this viewport.
    pub fn resume_renderer_presentation(
        &mut self,
        path: &str,
        request_id: u64,
        frame: PresentationFrame,
        manual_size: Option<[u32; 2]>,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
    ) -> bool {
        self.renderer.as_mut().is_some_and(|renderer| {
            renderer.owns_request(path, request_id)
                && renderer.stage_viewport(
                    frame,
                    Viewport::measured(x, y, width, height),
                    manual_size,
                    scale,
                    offset_x,
                    offset_y,
                )
        })
    }

    pub fn draw_pending_viewport(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.draw_pending_viewport();
        }
    }

    /// Applies sidecar recipe parameters and renders.
    pub fn sync_sidecar(&mut self, path: Option<&str>, sidecar: &Sidecar) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.sync_source_recipe(path, sidecar);
        }
    }

    pub fn pick_white_balance(&self, path: &str, x: f32, y: f32) -> Result<WhiteBalance, String> {
        let Some(renderer) = self.renderer.as_ref() else {
            return Err("The photo renderer is not ready.".to_owned());
        };
        renderer
            .pick_white_balance(path, x, y)
            .map_err(|error| error.to_string())
    }

    pub fn full_source_path(&self) -> Option<&str> {
        self.renderer.as_ref().and_then(Renderer::full_source_path)
    }

    pub fn gamut_scope(
        handle: &RendererManagerHandle,
        path: &str,
        recipe: Option<&EditRecipe>,
        version: ProcessVersion,
    ) -> Result<Option<GamutScope>, String> {
        Self::capture_scope(handle, path, recipe, version, None, |renderer| {
            renderer.enqueue_gamut_scope(path)
        })
    }

    pub fn display_scope(
        handle: &RendererManagerHandle,
        path: &str,
        recipe: Option<&EditRecipe>,
        version: ProcessVersion,
        kind: DisplayScopeKind,
    ) -> Result<Option<DisplayScope>, String> {
        Self::capture_scope(handle, path, recipe, version, Some(kind), |renderer| {
            renderer.enqueue_display_scope(path, kind)
        })
    }

    /// With no expected recipe, capture the latest rendered edit, including during a drag.
    fn capture_scope<T>(
        handle: &RendererManagerHandle,
        path: &str,
        recipe: Option<&EditRecipe>,
        version: ProcessVersion,
        kind: Option<DisplayScopeKind>,
        enqueue: impl FnOnce(&mut Renderer) -> PendingScope<T>,
    ) -> Result<Option<T>, String> {
        let (pending, generation) = loop {
            let mut manager = Self::lock(handle)?;
            let Some(renderer) = manager.renderer.as_mut() else {
                return Ok(None);
            };
            if !renderer.is_source_selected(path) {
                return Ok(None);
            }
            if let Some(prepare) = renderer.cold_scope(kind) {
                drop(manager);
                prepare();
                continue;
            }
            let Some(generation) = renderer.scope_request(path, recipe, version) else {
                return Ok(None);
            };
            break (enqueue(renderer), generation);
        };
        let scope = pending.finish().map_err(|error| format!("{error:#}"))?;
        let manager = Self::lock(handle)?;
        let latest = manager
            .renderer
            .as_ref()
            .and_then(|r| r.scope_request(path, None, version));
        Ok((latest == Some(generation)).then_some(scope))
    }

    pub fn source_white_balance(
        &self,
        path: &str,
        recipe: &EditRecipe,
    ) -> Option<WhiteBalanceInspection> {
        if self.full_source_path() != Some(path) {
            return None;
        }
        self.renderer
            .as_ref()
            .map(|renderer| renderer.inspect_white_balance(recipe))
    }

    /// Returns the current renderer inspection snapshot.
    pub fn inspection_snapshot(&self) -> Option<crate::renderer::InspectionSnapshot> {
        self.renderer
            .as_ref()
            .map(|renderer| renderer.inspection_snapshot())
    }

    /// Captures the current display output texture as a PNG file.
    pub fn capture_display_output_png(&self, path: &Path) -> Result<(u32, u32), String> {
        match self.renderer.as_ref() {
            Some(renderer) => renderer
                .capture_display_output_png(path)
                .map_err(|error| error.to_string()),
            None => Err("Renderer not initialized".to_string()),
        }
    }

    pub fn matches_active_edit(&self, source: &str, recipe: &EditRecipe) -> bool {
        self.renderer.as_ref().is_some_and(|renderer| {
            renderer
                .scope_request(source, Some(recipe), renderer.process_version())
                .is_some()
        })
    }

    /// Captures one display-output variant while restoring the live edit recipe afterward.
    ///
    /// This temporarily mutates the live renderer. A future offscreen capture/export
    /// path should replace this once the app can process recipe variants independently.
    pub fn capture_display_output_png_variant(
        &mut self,
        recipe: &EditRecipe,
        path: &Path,
        restore_recipe: &EditRecipe,
    ) -> Result<(u32, u32), String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("Renderer not initialized".to_string());
        };

        let version = renderer.process_version();
        renderer.update_edit_recipe(recipe, version);
        let capture_result = renderer
            .capture_display_output_png(path)
            .map_err(|error| error.to_string());

        renderer.update_edit_recipe(restore_recipe, version);
        capture_result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_pipeline_budget_ends_on_quiet_or_during_continuous_resize() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(cold_build_delay(None, start, start), Duration::ZERO);
        assert_eq!(cold_build_delay(Some(start), start, start + ms(60)), ms(20));
        assert_eq!(
            cold_build_delay(Some(start), start, start + ms(80)),
            Duration::ZERO
        );
        let recent = start + ms(1990);
        assert_eq!(cold_build_delay(Some(recent), start, recent), ms(10));
        let still_resizing = start + ms(2050);
        assert_eq!(
            cold_build_delay(Some(still_resizing), start, still_resizing),
            Duration::ZERO
        );
    }
}
