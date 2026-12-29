//! Private JSON-lines transport for one retained image, independent of Tauri.

use std::fs::Metadata;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use extents_lib::core::editing::{EditRecipe, ProcessVersion};
use extents_lib::renderer::offscreen::OffscreenImage;
use extents_lib::renderer::output::RenderSettings;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{load_source_sidecar, render_to_file, validate_output_path};

const MAX_REQUEST_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: u64,
    render: RenderRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderRequest {
    output: PathBuf,
    #[serde(default)]
    recipe: Option<EditRecipe>,
    #[serde(default)]
    process_version: Option<ProcessVersion>,
    #[serde(default)]
    settings: RenderSettings,
}

fn source_unchanged(source: &Path, initial: &Metadata) -> Result<()> {
    let current = std::fs::metadata(source).context("cannot inspect source image")?;
    ensure!(
        current.is_file()
            && current.len() == initial.len()
            && current.modified().ok() == initial.modified().ok(),
        "source image changed; reopen it before rendering"
    );
    Ok(())
}

pub(super) fn run(source: PathBuf) -> Result<()> {
    let initial = std::fs::metadata(&source).context("cannot inspect source image")?;
    ensure!(initial.is_file(), "source must be an image file");
    let mut image = None;
    let mut decoded_source = None;
    let mut render_index = 0u64;
    serve(io::stdin().lock(), io::stdout().lock(), |request| {
        source_unchanged(&source, &initial)?;
        validate_output_path(&request.output)?;
        request.settings.validate()?;
        let mut sidecar = match load_source_sidecar(&source) {
            Ok(sidecar) => sidecar,
            Err(error) => return Err(error),
        };
        let digest = &sidecar.revision().context("missing photo revision")?.source;
        if let Some(previous) = &decoded_source {
            ensure!(
                previous == digest,
                "source image changed; reopen it before rendering"
            );
        } else {
            decoded_source = Some(digest.clone());
        }
        if let Some(recipe) = request.recipe {
            if let Err(error) = sidecar.set_recipe(recipe) {
                return Err(error);
            }
        }
        if let Some(version) = request.process_version {
            sidecar.set_process_version(version);
        }
        let loaded_this_request = image.is_none();
        if image.is_none() {
            image =
                match OffscreenImage::open_with_process_version(&source, sidecar.process_version())
                {
                    Ok(loaded) => Some(loaded),
                    Err(error) => return Err(error),
                };
        }
        let mut result = render_to_file(
            image.as_mut().expect("source opened"),
            &sidecar,
            &request.settings,
            &request.output,
        )?;
        source_unchanged(&source, &initial)?;
        render_index += 1;
        result["worker"] = json!({
            "processId": std::process::id(), "sourceLoads": 1,
            "sourceLoadedThisRequest": loaded_this_request, "renderIndex": render_index,
        });
        Ok(result)
    })
}

fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    mut render: impl FnMut(RenderRequest) -> Result<Value>,
) -> Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let length = input
            .by_ref()
            .take((MAX_REQUEST_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if length == 0 {
            break;
        }
        if line.len() > MAX_REQUEST_BYTES {
            serde_json::to_writer(
                &mut output,
                &json!({"id":null,"error":"render request exceeds 64 KiB"}),
            )?;
            output.write_all(b"\n")?;
            output.flush()?;
            break;
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let mut id = Value::Null;
        let result = (|| {
            // Decode the typed request directly. Going through Value silently
            // accepts duplicate fields, including conflicting recipe values.
            let request: Request = match serde_json::from_slice(&line) {
                Ok(request) => request,
                Err(error) => {
                    id = serde_json::from_slice::<Value>(&line)
                        .ok()
                        .and_then(|v| v.get("id")?.as_u64())
                        .into();
                    return Err(error).context("invalid render request");
                }
            };
            id = request.id.into();
            render(request.render)
        })();
        let response = match result {
            Ok(result) => json!({"id":id,"result":result}),
            Err(error) => json!({"id":id,"error":format!("{error:#}")}),
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_and_failed_requests_do_not_poison_the_worker() -> Result<()> {
        let input = concat!(
            "not JSON\n",
            "{\"id\":1,\"unknown\":true}\n",
            "{\"id\":2,\"render\":{\"output\":\"failed.png\"}}\n",
            "{\"id\":3,\"render\":{\"output\":\"ok.png\"}}\n"
        );
        let mut output = Vec::new();
        let mut attempts = 0;
        serve(input.as_bytes(), &mut output, |request| {
            attempts += 1;
            ensure!(
                request.output != Path::new("failed.png"),
                "fixture render failure"
            );
            Ok(json!({"width":10}))
        })?;
        let responses = String::from_utf8(output)?
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        assert_eq!(attempts, 2);
        assert!(responses[0]["id"].is_null());
        assert_eq!(responses[1]["id"], 1);
        assert!(responses[2]["error"]
            .as_str()
            .unwrap()
            .contains("fixture render failure"));
        assert_eq!(responses[3]["id"], 3);
        assert_eq!(responses[3]["result"]["width"], 10);
        Ok(())
    }

    #[test]
    fn worker_rejects_duplicate_values_and_unavailable_processes() -> Result<()> {
        for fields in [
            r#""recipe":{"exposure_ev":1,"exposure_ev":2}"#,
            r#""recipe":{"white_balance":null,"white_balance":{"mode":"cloudy"}}"#,
            r#""process_version":2"#,
            r#""process_version":3"#,
        ] {
            let line = format!(r#"{{"id":4,"render":{{"output":"unsafe.png",{fields}}}}}"#);
            let mut output = Vec::new();
            serve(line.as_bytes(), &mut output, |_| panic!("must not render"))?;
            let response: Value = serde_json::from_slice(&output)?;
            assert_eq!(response["id"], 4);
            assert!(response["error"].is_string());
        }
        Ok(())
    }

    #[test]
    fn oversized_messages_are_bounded_and_end_the_connection() -> Result<()> {
        let mut output = Vec::new();
        serve(
            vec![b' '; MAX_REQUEST_BYTES + 5].as_slice(),
            &mut output,
            |_| panic!("must not render"),
        )?;
        let response: Value = serde_json::from_slice(&output)?;
        assert!(response["error"].as_str().unwrap().contains("64 KiB"));
        Ok(())
    }

    #[test]
    fn source_changes_are_detected_without_a_gpu() -> Result<()> {
        let path =
            std::env::temp_dir().join(format!("extents-worker-source-{}", std::process::id()));
        std::fs::write(&path, b"initial")?;
        let initial = std::fs::metadata(&path)?;
        source_unchanged(&path, &initial)?;
        std::fs::write(&path, b"replaced source")?;
        assert!(source_unchanged(&path, &initial).is_err());
        std::fs::remove_file(path)?;
        Ok(())
    }
}
