use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use log::{info, warn};
use tauri::WebviewWindow;

use super::image_load::{
    set_requested_input_from_path, spawn_full_image_load, swap_requested_input,
};
use super::input::Input;
use super::inspection::{DisplayScope, DisplayScopeKind, GamutScope};
use super::processing_graph::PendingScope;
use super::renderer::Renderer;
use super::schedule::RenderState;
use crate::core::editing::{EditRecipe, ProcessVersion, WhiteBalance, WhiteBalanceInspection};
use crate::core::sidecar::Sidecar;

pub type RendererManagerHandle = Arc<Mutex<RendererManager>>;

/// Command-facing owner of the active renderer lifecycle.
///
/// The manager keeps the optional live renderer behind one boundary and
/// coordinates image request startup, viewport updates, render pacing, and
/// request-aware image loads.
pub struct RendererManager {
    renderer: Option<Renderer>,
}

impl RendererManager {
    /// Creates a renderer manager with no initialized renderer.
    pub fn new() -> Self {
        Self { renderer: None }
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

        renderer.render();

        self.renderer = Some(renderer);

        Ok(())
    }

    /// Updates the surface size when the window is resized.
    pub fn resize_surface(&mut self, width: u32, height: u32) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.resize(width, height);
        }
    }

    /// Starts a new image request and optionally applies the first proxy image.
    pub fn load_image(
        handle: RendererManagerHandle,
        path: String,
        sidecar: Option<&Sidecar>,
        preview_path: Option<String>,
        viewport_x: f32,
        viewport_y: f32,
        viewport_width: f32,
        viewport_height: f32,
        defer_full_image_load: bool,
    ) -> Result<u64, String> {
        let preview_label = preview_path.as_deref().unwrap_or("<none>");

        let request_id = {
            let mut manager = match Self::lock(&handle) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
            let Some(renderer) = manager.renderer.as_mut() else {
                return Err("Renderer not initialized".to_string());
            };

            renderer.update_proxy_viewport(viewport_x, viewport_y, viewport_width, viewport_height);

            let request_id = renderer.begin_image_request(&path, sidecar);
            info!(
                "[RendererManager] Image request {} defer_full={} preview={}",
                request_id, defer_full_image_load, preview_label
            );

            request_id
        };

        if let Some(preview_path) = preview_path {
            if let Err(error) = set_requested_input_from_path(&preview_path, request_id, &handle) {
                warn!(
                    "[RendererManager] Failed to load preview texture from {preview_path}: {error}"
                );
            }
        }

        if !defer_full_image_load {
            spawn_full_image_load(path, request_id, handle);
        } else {
            info!(
                "[RendererManager] Deferring full decode for request {}",
                request_id
            );
        }

        Ok(request_id)
    }

    /// Starts a deferred full-image load if the request is still current.
    pub fn start_full_image_load(
        handle: RendererManagerHandle,
        path: String,
        request_id: u64,
    ) -> Result<(), String> {
        let should_start = {
            let manager = match Self::lock(&handle) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
            let Some(renderer) = manager.renderer.as_ref() else {
                return Err("Renderer not initialized".to_string());
            };

            renderer.is_request_active(request_id)
        };

        if !should_start {
            info!(
                "[RendererManager] start_full_image_load skipped (inactive request {})",
                request_id
            );
            return Ok(());
        }

        spawn_full_image_load(path, request_id, handle);

        Ok(())
    }

    /// Builds and swaps a requested proxy input.
    pub async fn swap_requested_texture(
        handle: RendererManagerHandle,
        path: String,
        request_id: u64,
    ) -> Result<(), String> {
        swap_requested_input(path, request_id, handle).await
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
    pub fn update_transform(&mut self, scale: f32, offset_x: f32, offset_y: f32) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.update_transform(scale, offset_x, offset_y);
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

    /// Restores presentation after atomically applying the active viewport state.
    pub fn resume_renderer_presentation(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
    ) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.update_proxy_viewport(x, y, width, height);
            renderer.update_vertices();
            renderer.update_transform(scale, offset_x, offset_y);
            renderer.set_presentation_suspended(false);
            renderer.render();
        }
    }

    /// Applies sidecar recipe parameters and renders.
    pub fn sync_sidecar(&mut self, path: Option<&str>, sidecar: &Sidecar) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.sync_source_recipe(path, sidecar);
        }
    }

    pub(super) fn set_input_for_active_request(
        &mut self,
        request_id: u64,
        input: Input,
        input_build_ms: Option<f64>,
        full_path: Option<&str>,
        saved: Option<&Sidecar>,
    ) {
        if let Some(renderer) = self.renderer.as_mut() {
            if renderer.is_request_active(request_id) {
                renderer.set_input(input, input_build_ms, full_path, saved);
                renderer.render();
            }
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
            if !renderer.is_scope_source_selected(path) {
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

    pub(super) fn complete_image_request(&mut self, request_id: u64) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.complete_image_request(request_id);
        }
    }

    pub(super) fn attach_load_handle(
        &mut self,
        request_id: u64,
        handle: tauri::async_runtime::JoinHandle<()>,
    ) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.attach_load_handle(request_id, handle);
        } else {
            handle.abort();
        }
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
