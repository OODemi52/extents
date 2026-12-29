use crate::app::AppState;
use crate::core::editing::{EditRecipe, ProcessVersion, WhiteBalanceInspection};
use crate::core::sidecar::Sidecar;
use crate::renderer::{
    DisplayScopeKind, FullImageInfo, InspectionSnapshot, PresentationFrame, RenderState,
    RendererManager, Viewport,
};
use log::{info, warn};
use tauri::State;

#[tauri::command]
pub fn init_renderer(state: State<AppState>) -> Result<(), String> {
    let window = state.window.clone();
    let mut manager = match RendererManager::lock(&state.renderer_manager) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    manager.init_renderer(window)
}

#[tauri::command]
pub fn resize_surface(width: u32, height: u32, state: State<AppState>) {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.resize_surface(width, height),
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn load_image(
    path: String,
    sidecar: Option<Sidecar>,
    viewport_x: f32,
    viewport_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    frame: PresentationFrame,
    fit_scale: f32,
    state: State<AppState>,
) -> Result<u64, String> {
    info!("[CMD] Loading image from path: {}", path);
    if let Some(sidecar) = &sidecar {
        sidecar.validate(&path).map_err(|error| error.to_string())?;
    }

    let mut manager = RendererManager::lock(&state.renderer_manager)?;
    manager.load_image(
        &path,
        sidecar.as_ref(),
        frame,
        Viewport::measured(viewport_x, viewport_y, viewport_width, viewport_height),
        fit_scale,
    )
}

#[tauri::command]
pub async fn start_full_image_load(
    path: String,
    request_id: u64,
    state: State<'_, AppState>,
) -> Result<FullImageInfo, String> {
    info!(
        "[CMD] start_full_image_load request {} path {}",
        request_id, path
    );
    RendererManager::start_full_image_load(state.renderer_manager.clone(), path, request_id).await
}

#[tauri::command]
pub async fn swap_requested_texture(
    source_path: String,
    path: String,
    request_id: u64,
    state: State<'_, AppState>,
) -> Result<[u32; 2], String> {
    info!(
        "[CMD] swap_requested_texture request {} path {}",
        request_id, path
    );
    RendererManager::swap_requested_texture(
        state.renderer_manager.clone(),
        source_path,
        path,
        request_id,
    )
    .await
}

#[tauri::command]
pub fn update_viewport(x: f32, y: f32, width: f32, height: f32, state: State<AppState>) {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.update_viewport(x, y, width, height),
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn update_transform(
    scale: f32,
    offset_x: f32,
    offset_y: f32,
    manual_size: Option<[u32; 2]>,
    state: State<AppState>,
) {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.update_transform(scale, offset_x, offset_y, manual_size),
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn pick_white_balance(
    path: String,
    x: f32,
    y: f32,
    state: State<AppState>,
) -> Result<crate::core::editing::WhiteBalance, String> {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(manager) => manager.pick_white_balance(&path, x, y),
        Err(error) => Err(error),
    }
}

#[tauri::command]
pub fn set_frame_opening(frame: PresentationFrame, state: State<AppState>) -> Result<(), String> {
    RendererManager::lock(&state.renderer_manager)?.set_frame_opening(frame);
    Ok(())
}

#[tauri::command]
pub fn set_clipping_preview(
    shadows: bool,
    highlights: bool,
    state: State<AppState>,
) -> Result<(), String> {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => {
            manager.set_clipping_preview(shadows, highlights);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[tauri::command]
pub fn should_render_frame(state: State<AppState>) -> bool {
    match RendererManager::try_lock_frame(&state.renderer_manager) {
        Ok(Some(manager)) => manager.should_render_frame(),
        Ok(None) => false,
        Err(error) => {
            warn!("{error}");
            false
        }
    }
}

#[tauri::command]
pub fn render_frame(state: State<AppState>) {
    match RendererManager::try_lock_frame(&state.renderer_manager) {
        Ok(Some(mut manager)) => manager.render_frame(),
        Ok(None) => {}
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn clear_renderer(state: State<AppState>) {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.clear_renderer(),
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn set_render_state(state_str: String, state: State<AppState>) {
    let render_state = match state_str.as_str() {
        "active" => RenderState::Active,
        "idle" => RenderState::Idle,
        "paused" => RenderState::Paused,
        _ => RenderState::Idle,
    };

    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.set_render_state(render_state),
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn suspend_renderer_presentation(state: State<AppState>) {
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.suspend_renderer_presentation(),
        Err(error) => warn!("{error}"),
    }
}

#[tauri::command]
pub fn resume_renderer_presentation(
    path: String,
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
    state: State<AppState>,
) -> Result<bool, String> {
    // This command runs on the window thread. A resize worker may be
    // reconfiguring Metal while a new input is uploaded. Never wait here.
    let Some(mut manager) = RendererManager::try_lock_frame(&state.renderer_manager)? else {
        return Ok(false);
    };
    if manager.resume_renderer_presentation(
        &path,
        request_id,
        frame,
        manual_size,
        x,
        y,
        width,
        height,
        scale,
        offset_x,
        offset_y,
    ) {
        // Metal can block for a shader compile even with the manager unlocked.
        // Send no captured frame or photo to the worker. A resize, suspension,
        // or selection change can satisfy or supersede the pending draw.
        let handle = state.renderer_manager.clone();
        tauri::async_runtime::spawn_blocking(move || match RendererManager::lock(&handle) {
            Ok(mut manager) => manager.draw_pending_viewport(),
            Err(error) => warn!("{error}"),
        });
    }
    Ok(true)
}

#[tauri::command]
pub fn get_renderer_inspection(
    state: State<AppState>,
) -> Result<Option<InspectionSnapshot>, String> {
    let manager = match RendererManager::lock(&state.renderer_manager) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(manager.inspection_snapshot())
}

#[tauri::command]
pub async fn get_gamut_scope(
    path: String,
    recipe: Option<EditRecipe>,
    process_version: ProcessVersion,
    packed: Option<bool>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    if let Some(recipe) = &recipe {
        recipe.validate().map_err(|error| error.to_string())?;
    }
    let handle = state.renderer_manager.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let scope = RendererManager::gamut_scope(&handle, &path, recipe.as_ref(), process_version)?;
        super::scope_response::response(scope, packed.unwrap_or(false))
    })
    .await
    .map_err(|error| format!("Gamut scope worker failed: {error}"))?
}

#[tauri::command]
pub async fn get_display_scope(
    path: String,
    kind: DisplayScopeKind,
    recipe: Option<EditRecipe>,
    process_version: ProcessVersion,
    packed: Option<bool>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    if let Some(recipe) = &recipe {
        recipe.validate().map_err(|error| error.to_string())?;
    }
    let handle = state.renderer_manager.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let scope =
            RendererManager::display_scope(&handle, &path, recipe.as_ref(), process_version, kind)?;
        super::scope_response::response(scope, packed.unwrap_or(false))
    })
    .await
    .map_err(|error| format!("Display scope worker failed: {error}"))?
}

#[tauri::command]
pub fn get_source_white_balance(
    path: String,
    recipe: EditRecipe,
    state: State<AppState>,
) -> Result<Option<WhiteBalanceInspection>, String> {
    if let Err(error) = recipe.validate() {
        return Err(error.to_string());
    }
    match RendererManager::lock(&state.renderer_manager) {
        Ok(manager) => Ok(manager.source_white_balance(&path, &recipe)),
        Err(error) => Err(error),
    }
}
