use super::{frame, library, lock, native, Editor, ID};
use crate::{
    core::{
        cache::manager::CacheType,
        editing::EditRecipe,
        image,
        inspection::checkpoints::{
            self, InspectionCheckpointArtifactCaptureInput, InspectionCheckpointSetInput,
        },
    },
    renderer::{DisplayScopeKind, RendererManager},
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, to_value, Value};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Thumbnail {
        id: u64,
    },
    Metadata {
        id: u64,
    },
    Annotate {
        ids: Vec<u64>,
        rating: Option<i64>,
        flag: Option<String>,
    },
    Select {
        id: u64,
        width: u32,
        height: u32,
    },
    Preview {
        token: u64,
    },
    Develop {
        token: u64,
    },
    Edit {
        token: u64,
        serial: u64,
        recipe: EditRecipe,
    },
    Save {
        token: u64,
        serial: u64,
    },
    View {
        token: u64,
        width: u32,
        height: u32,
        basis: Option<[u32; 2]>,
        zoom: f32,
        x: f32,
        y: f32,
    },
    Clipping {
        token: u64,
        shadows: bool,
        highlights: bool,
    },
    Sample {
        token: u64,
        serial: u64,
        x: f32,
        y: f32,
    },
    Illuminant {
        token: u64,
    },
    Scope {
        token: u64,
        kind: DisplayScopeKind,
    },
    Gamut {
        token: u64,
    },
    Checkpoint {
        token: u64,
        serial: u64,
        label: String,
        viewport: Value,
    },
    Checkpoints {
        token: u64,
    },
    RemoveCheckpoint {
        token: u64,
        checkpoint: i64,
    },
    CacheSize {},
    ClearCache {},
}

impl Editor {
    /// Read the oriented texture size while the document still owns this
    /// generation. A full upload can overtake a successful preview reply.
    fn loaded_dimensions(&self, token: u64, full: bool) -> Result<[u32; 2]> {
        self.active(token, |doc| {
            doc.unchanged()?;
            let gpu = lock(&self.gpu)?;
            ensure!(
                gpu.full_source_path() == full.then_some(doc.path.as_str()),
                "This image was superseded."
            );
            let image = gpu
                .inspection_snapshot()
                .and_then(|snapshot| snapshot.image)
                .context("No image is loaded.")?;
            Ok([image.width, image.height])
        })
    }

    pub(super) fn execute(&self, req: Request) -> Result<Value> {
        use Request::*;
        match req {
            Thumbnail { id } => {
                let path = self.path(id)?;
                let thumb = native(
                    self.runtime
                        .block_on(image::get_or_create_thumbnail(&self.cache, &path)),
                )?;
                Ok(json!(thumb.path))
            }
            Metadata { id } => Ok(to_value(image::extract_exif_metadata(&self.path(id)?)?)?),
            Annotate { ids, rating, flag } => {
                library::annotate(&self.library, &self.db, ids, rating, flag)?;
                Ok(json!(true))
            }
            Select { id, width, height } => self.select(id, width, height),
            Preview { token } => {
                let path = self.active(token, |d| {
                    d.unchanged()?;
                    Ok(d.path.clone())
                })?;
                let proxy = native(
                    self.runtime
                        .block_on(image::get_or_create_preview(&self.cache, &path)),
                )?;
                let proxy = proxy
                    .path
                    .into_os_string()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("Invalid preview path"))?;
                self.active(token, |d| d.unchanged())?;
                native(
                    self.runtime
                        .block_on(RendererManager::swap_requested_texture(
                            self.gpu.clone(),
                            path,
                            proxy,
                            token,
                        )),
                )?;
                Ok(json!(self.loaded_dimensions(token, false)?))
            }
            Develop { token } => {
                let path = self.active(token, |d| {
                    d.unchanged()?;
                    Ok(d.path.clone())
                })?;
                let info = native(
                    self.runtime
                        .block_on(RendererManager::start_full_image_load(
                            self.gpu.clone(),
                            path,
                            token,
                        )),
                )?;
                Ok(json!({
                    "profileFallback": info.profile_fallback,
                    "dimensions": self.loaded_dimensions(token, true)?,
                }))
            }
            Edit {
                token,
                serial,
                recipe,
            } => self.active(token, |doc| {
                let mut renderer = lock(&self.gpu)?;
                doc.apply(token, serial, recipe)?;
                renderer.sync_sidecar(Some(&doc.path), &doc.live);
                Ok(json!(doc.dirty()))
            }),
            Save { token, serial } => self.save(token, serial),
            View {
                token,
                width,
                height,
                basis,
                zoom,
                x,
                y,
            } => self.active(token, |doc| {
                let frame = frame(width, height)?;
                if let Some([w, h]) = basis {
                    super::frame(w, h)?;
                }
                ensure!(
                    (0.01..=256.).contains(&zoom) && x.abs() <= 8_388_608. && y.abs() <= 8_388_608.,
                    "Invalid image placement."
                );
                native(lock(&self.gpu)?.present_stage(
                    &doc.path,
                    token,
                    frame,
                    basis,
                    zoom,
                    [x, y],
                ))?;
                Ok(json!(true))
            }),
            Clipping {
                token,
                shadows,
                highlights,
            } => self.active(token, |_| {
                let mut gpu = lock(&self.gpu)?;
                gpu.set_clipping_preview(shadows, highlights);
                Ok(json!(true))
            }),
            Sample {
                token,
                serial,
                x,
                y,
            } => self.active(token, |doc| {
                ensure!(serial == doc.serial, "The current edit changed.");
                let wb = native(lock(&self.gpu)?.pick_white_balance(&doc.path, x, y))?;
                Ok(to_value(wb)?)
            }),
            Illuminant { token } => self.active(token, |d| {
                Ok(to_value(
                    lock(&self.gpu)?.source_white_balance(&d.path, d.live.recipe()),
                )?)
            }),
            Scope { token, kind } => {
                let (path, version) =
                    self.active(token, |d| Ok((d.path.clone(), d.live.process_version())))?;
                let scope = native(RendererManager::display_scope(
                    &self.gpu, &path, None, version, kind,
                ))?;
                Ok(to_value(scope)?)
            }
            Gamut { token } => {
                let (path, version) =
                    self.active(token, |d| Ok((d.path.clone(), d.live.process_version())))?;
                Ok(to_value(native(RendererManager::gamut_scope(
                    &self.gpu, &path, None, version,
                ))?)?)
            }
            Checkpoint {
                token,
                serial,
                label,
                viewport,
            } => {
                ensure!(label.len() <= 256, "Choose a shorter name.");
                let (source_path, recipe) = self.active(token, |d| {
                    ensure!(serial == d.serial, "The edit changed.");
                    d.unchanged()?;
                    Ok((d.path.clone(), to_value(d.live.recipe())?))
                })?;
                let directory = native(checkpoints::checkpoint_artifact_dir(
                    dirs::data_local_dir()
                        .context("Missing app support folder")?
                        .join(ID),
                ))?;
                let checkpoint = native(checkpoints::create_checkpoint_set(
                    InspectionCheckpointSetInput {
                        source_path,
                        label: Some(label.clone()),
                        active_layout: "detail".into(),
                        viewport,
                        edit_recipe: recipe.clone(),
                        notes: None,
                    },
                    env!("CARGO_PKG_VERSION"),
                    &self.gpu,
                    &self.db,
                ))?;
                let result = checkpoints::capture_checkpoint_artifact(
                    InspectionCheckpointArtifactCaptureInput {
                        checkpoint_id: checkpoint.id,
                        variant_index: 0,
                        label,
                        edit_recipe: recipe.clone(),
                        restore_edit_recipe: recipe,
                    },
                    directory,
                    self.gpu.clone(),
                    self.db.clone(),
                );
                if result.is_err() {
                    let _ = checkpoints::delete_checkpoint(&self.db, checkpoint.id);
                }
                Ok(to_value(native(result)?)?)
            }
            Checkpoints { token } => {
                let path = self.active(token, |d| Ok(d.path.clone()))?;
                Ok(to_value(native(
                    checkpoints::list_checkpoints_for_source_path(&self.db, &path, Some(100)),
                )?)?)
            }
            RemoveCheckpoint { token, checkpoint } => {
                let path = self.active(token, |d| Ok(d.path.clone()))?;
                let entries = native(checkpoints::list_checkpoints_for_source_path(
                    &self.db,
                    &path,
                    Some(100),
                ))?;
                ensure!(
                    entries.iter().any(|item| item.id == checkpoint),
                    "This checkpoint belongs to a different photo."
                );
                native(checkpoints::delete_checkpoint(&self.db, checkpoint))?;
                Ok(json!(true))
            }
            CacheSize {} => Ok(json!(native(
                self.runtime
                    .block_on(self.cache.get_cache_size(CacheType::All))
            )?)),
            ClearCache {} => {
                native(
                    self.runtime
                        .block_on(self.cache.clear_cache(CacheType::All)),
                )?;
                Ok(json!(true))
            }
        }
    }
}
