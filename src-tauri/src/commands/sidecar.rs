use crate::app::AppState;
use crate::core::sidecar::{
    load_sidecar as load_sidecar_document, save_sidecar as save_sidecar_document, EditRevision,
    Sidecar,
};
use crate::renderer::RendererManager;
use tauri::State;

// The import offer belongs to the desktop. It is never written to disk.
#[derive(serde::Serialize)]
pub struct DesktopEdit {
    #[serde(flatten)]
    document: Sidecar,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_exposure: Option<f32>,
}

#[tauri::command]
pub async fn load_sidecar(path: String) -> Result<DesktopEdit, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let document = load_sidecar_document(&path).map_err(|e| e.to_string())?;
        Ok(DesktopEdit {
            previous_exposure: document.legacy_exposure(),
            document,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_sidecar(path: String, sidecar: Sidecar) -> Result<EditRevision, String> {
    tauri::async_runtime::spawn_blocking(move || {
        save_sidecar_document(&path, &sidecar).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn sync_sidecar(path: String, sidecar: Sidecar, state: State<AppState>) -> Result<(), String> {
    if !sidecar.belongs_to(&path) {
        return Err("This edit belongs to another photo".into());
    }
    if let Err(error) = sidecar.validate("<active image>") {
        return Err(error.to_string());
    }
    match RendererManager::lock(&state.renderer_manager) {
        Ok(mut manager) => manager.sync_sidecar(Some(&path), &sidecar),
        Err(error) => return Err(error),
    }
    Ok(())
}
