use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{ensure, Context, Result};
use extents_lib::core::editing::{EditRecipe, ProcessVersion, WhiteBalance};
use extents_lib::core::sidecar::{
    load_sidecar, save_sidecar, sidecar_path_for_image, EditRevision, Sidecar,
};
use extents_lib::renderer::offscreen::OffscreenImage;
use extents_lib::renderer::output::{RenderSettings, RenderSize};

#[path = "extents_cli/worker.rs"]
mod worker;

const USAGE: &str = r#"Usage: extents-cli render <image> --output <new.png> [--recipe <recipe.json>] [adjustments] [--process-version 1] [--max-long-edge <pixels> | --full-resolution]
       extents-cli save-recipe <image> [--recipe <recipe.json>] [adjustments] [--process-version 1] [--if-revision <json>]
       extents-cli worker <image>

Flags change named settings on the saved edit. --recipe replaces the entire
edit. Omitted numbers default to zero. A missing or null white_balance uses
the source white balance with relative warmth and tint. Flags apply last.
For example, on a photo saved with Tungsten, --exposure-ev 1 keeps Tungsten.
--recipe neutral.json --exposure-ev 1 with {} in neutral.json resets the
white balance and sets exposure to +1 stop. Only process 1 is supported.

--exposure-ev uses stops. --contrast, --highlights, --shadows, --whites,
--blacks, --temperature, --tint, --saturation and --vibrance use -100 to 100.
Zero is neutral. Positive temperature adds warmth and positive tint adds magenta.
--white-balance accepts as_shot, auto, daylight, cloudy, shade, tungsten,
fluorescent, flash, null, or JSON like '{"mode":"custom","kelvin":4600,"tint":12}'.
These absolute choices supersede the relative temperature and tint controls.

render creates an 8-bit sRGB PNG without changing the source or edit. Default
long edge is 1600 pixels. --full-resolution keeps the source dimensions.
worker retains one decoded image and accepts JSON lines on stdin. An optional
render.recipe replaces the whole edit. render.process_version must be 1 if set.
save-recipe requires a recipe, adjustment or process flag. It atomically writes
<filename>.<ext>.exts beside the image. Supply the JSON revision returned by
render with --if-revision to reject a stale write. A desktop already showing
that image needs to reload the edit. All commands return JSON to stdout."#;

enum Arguments {
    Render(RenderArguments),
    SaveRecipe(RecipeArguments),
    Worker(PathBuf),
}

struct RecipeArguments {
    source: PathBuf,
    recipe: Option<PathBuf>,
    exposure_ev: Option<f32>,
    adjustments: Vec<(String, f32)>,
    expected: Option<EditRevision>,
    process_version: Option<ProcessVersion>,
    white_balance: Option<Option<WhiteBalance>>,
}

struct RenderArguments {
    edits: RecipeArguments,
    output: PathBuf,
    settings: RenderSettings,
}

fn parse_arguments(args: impl IntoIterator<Item = OsString>) -> Result<Option<Arguments>> {
    let mut args = args.into_iter();
    let command = match args.next().context("missing command; use --help for usage") {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    if command == "--help" || command == "-h" {
        return Ok(None);
    }
    if command == "worker" {
        let source = args.next().context("worker requires a source image")?;
        if source == "--help" || source == "-h" {
            return Ok(None);
        }
        ensure!(
            !source.to_string_lossy().starts_with('-') && args.next().is_none(),
            "worker accepts exactly one source image"
        );
        return Ok(Some(Arguments::Worker(PathBuf::from(source))));
    }
    ensure!(
        command == "render" || command == "save-recipe",
        "unknown command; use --help for usage"
    );
    let render = command == "render";
    let (mut source, mut output, mut recipe, mut exposure_ev) = (None, None, None, None);
    let mut adjustments = Vec::<(String, f32)>::new();
    let mut expected = None;
    let mut process_version = None;
    let mut white_balance = None;
    let mut settings = RenderSettings::default();
    let mut explicit_size = false;
    while let Some(arg) = args.next() {
        let name = arg.to_str().unwrap_or("");
        if name == "--help" || name == "-h" {
            return Ok(None);
        }
        if name == "--full-resolution" {
            ensure!(render, "--full-resolution is only supported by render");
            ensure!(
                !explicit_size,
                "choose either --max-long-edge or --full-resolution once"
            );
            settings.size = RenderSize::Full;
            explicit_size = true;
            continue;
        }
        if name.starts_with('-') {
            ensure!(
                matches!(
                    name,
                    "--output"
                        | "--recipe"
                        | "--if-revision"
                        | "--process-version"
                        | "--white-balance"
                        | "--exposure-ev"
                        | "--max-long-edge"
                        | "--contrast"
                        | "--highlights"
                        | "--shadows"
                        | "--whites"
                        | "--blacks"
                        | "--temperature"
                        | "--tint"
                        | "--saturation"
                        | "--vibrance"
                ),
                "unknown option: {name}"
            );
            let value = match args
                .next()
                .with_context(|| format!("missing value for {name}"))
            {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
            match name {
                "--output" => {
                    ensure!(render, "--output is only supported by render");
                    ensure!(output.is_none(), "duplicate --output");
                    output = Some(PathBuf::from(value));
                }
                "--recipe" => {
                    ensure!(recipe.is_none(), "duplicate --recipe");
                    recipe = Some(PathBuf::from(value));
                }
                "--if-revision" => {
                    ensure!(
                        !render && expected.is_none(),
                        "--if-revision can be specified once on save-recipe"
                    );
                    expected = Some(
                        serde_json::from_str(value.to_str().context("invalid revision")?)
                            .context("invalid revision")?,
                    );
                }
                "--process-version" => {
                    ensure!(process_version.is_none(), "duplicate --process-version");
                    let Some(number) = value.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                        anyhow::bail!("--process-version requires an integer");
                    };
                    process_version = match ProcessVersion::try_from(number) {
                        Ok(version) => Some(version),
                        Err(error) => anyhow::bail!("{error}"),
                    };
                }
                "--white-balance" => {
                    ensure!(white_balance.is_none(), "duplicate --white-balance");
                    let Some(setting) = value.to_str() else {
                        anyhow::bail!("invalid white balance");
                    };
                    white_balance = match parse_white_balance(setting) {
                        Ok(value) => Some(value),
                        Err(error) => return Err(error),
                    };
                }
                "--exposure-ev" => {
                    ensure!(exposure_ev.is_none(), "duplicate --exposure-ev");
                    let ev: f32 = match match value.to_str().context("exposure must be a number") {
                        Ok(value) => value,
                        Err(error) => return Err(error.into()),
                    }
                    .parse()
                    .context("invalid exposure")
                    {
                        Ok(value) => value,
                        Err(error) => return Err(error),
                    };
                    if let Err(error) = (EditRecipe {
                        exposure_ev: ev,
                        ..Default::default()
                    })
                    .validate()
                    {
                        return Err(error);
                    }
                    exposure_ev = Some(ev);
                }
                "--contrast" | "--highlights" | "--shadows" | "--whites" | "--blacks"
                | "--temperature" | "--tint" | "--saturation" | "--vibrance" => {
                    ensure!(
                        adjustments.iter().all(|(key, _)| key != name),
                        "duplicate {name}"
                    );
                    let amount: f32 = value
                        .to_str()
                        .context("adjustment must be a number")?
                        .parse()
                        .with_context(|| format!("invalid {name}"))?;
                    ensure!(
                        amount.is_finite() && (-100.0..=100.0).contains(&amount),
                        "{name} must be between -100 and 100"
                    );
                    adjustments.push((name.to_owned(), amount));
                }
                "--max-long-edge" => {
                    ensure!(render, "--max-long-edge is only supported by render");
                    ensure!(
                        !explicit_size,
                        "choose either --max-long-edge or --full-resolution once"
                    );
                    let max_long_edge =
                        match match value.to_str().context("preview size must be an integer") {
                            Ok(value) => value,
                            Err(error) => return Err(std::convert::From::from(error)),
                        }
                        .parse()
                        .context("invalid preview size")
                        {
                            Ok(value) => value,
                            Err(error) => return Err(std::convert::From::from(error)),
                        };
                    ensure!(max_long_edge > 0, "preview size must be greater than zero");
                    settings.size = RenderSize::Fit { max_long_edge };
                    explicit_size = true;
                }
                _ => unreachable!(),
            }
        } else {
            ensure!(source.is_none(), "only one source image is supported");
            source = Some(PathBuf::from(arg));
        }
    }
    let edits = RecipeArguments {
        source: match source.context("missing source image; use --help for usage") {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        },
        recipe,
        exposure_ev,
        adjustments,
        expected,
        process_version,
        white_balance,
    };
    if !render {
        ensure!(
            edits.recipe.is_some()
                || edits.exposure_ev.is_some()
                || !edits.adjustments.is_empty()
                || edits.process_version.is_some()
                || edits.white_balance.is_some(),
            "save-recipe requires a recipe, adjustment, white balance or process version"
        );
        return Ok(Some(Arguments::SaveRecipe(edits)));
    }
    let output = match output.context("missing --output; use --help for usage") {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    ensure!(
        output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
        "output must have a .png extension"
    );
    Ok(Some(Arguments::Render(RenderArguments {
        edits,
        output,
        settings,
    })))
}

fn load_source_sidecar(source: &Path) -> Result<Sidecar> {
    let Some(path) = source.to_str() else {
        anyhow::bail!("source path must be valid UTF-8");
    };
    load_sidecar(path).map_err(Into::into)
}

fn parse_white_balance(setting: &str) -> Result<Option<WhiteBalance>> {
    let setting = setting.trim();
    let choice = if setting.starts_with('{') || setting == "null" {
        serde_json::from_str(setting)
    } else {
        serde_json::from_value(serde_json::json!({"mode": setting}))
    };
    match choice {
        Ok(selection) => Ok(selection),
        Err(error) => Err(error).context("invalid --white-balance setting"),
    }
}

fn load_edited_sidecar(args: &RecipeArguments) -> Result<Sidecar> {
    let mut sidecar = match load_source_sidecar(&args.source) {
        Ok(sidecar) => sidecar,
        Err(error) => return Err(error),
    };
    let mut recipe: EditRecipe = if let Some(path) = &args.recipe {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => return Err(error).context("cannot read recipe JSON"),
        };
        // Decode from the original bytes so duplicate recipe keys are rejected.
        match serde_json::from_slice(&bytes) {
            Ok(recipe) => recipe,
            Err(error) => return Err(error).context("invalid recipe JSON"),
        }
    } else {
        sidecar.recipe().clone()
    };
    if let Some(white_balance) = args.white_balance {
        recipe.white_balance = white_balance;
    }
    if let Some(ev) = args.exposure_ev {
        recipe.exposure_ev = ev;
    }
    for (name, value) in &args.adjustments {
        match name.as_str() {
            "--contrast" => recipe.contrast = *value,
            "--highlights" => recipe.highlights = *value,
            "--shadows" => recipe.shadows = *value,
            "--whites" => recipe.whites = *value,
            "--blacks" => recipe.blacks = *value,
            "--temperature" => recipe.temperature = *value,
            "--tint" => recipe.tint = *value,
            "--saturation" => recipe.saturation = *value,
            "--vibrance" => recipe.vibrance = *value,
            _ => unreachable!("validated adjustment"),
        }
    }
    if let Err(error) = sidecar.set_recipe(recipe) {
        return Err(error);
    }
    if let Some(version) = args.process_version {
        sidecar.set_process_version(version);
    }
    Ok(sidecar)
}

fn render(args: RenderArguments) -> Result<serde_json::Value> {
    if let Err(error) = validate_output_path(&args.output) {
        return Err(error.into());
    }
    let sidecar = match load_edited_sidecar(&args.edits) {
        Ok(sidecar) => sidecar,
        Err(error) => return Err(error),
    };
    let mut image = match OffscreenImage::open_with_process_version(
        &args.edits.source,
        sidecar.process_version(),
    ) {
        Ok(image) => image,
        Err(error) => return Err(error),
    };
    render_to_file(&mut image, &sidecar, &args.settings, &args.output)
}

fn validate_output_path(output: &std::path::Path) -> Result<()> {
    ensure!(
        output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
        "output must have a .png extension"
    );
    ensure!(
        !match output.try_exists() {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        },
        "output already exists; choose a new PNG path"
    );
    Ok(())
}

fn render_to_file(
    image: &mut OffscreenImage,
    sidecar: &Sidecar,
    settings: &RenderSettings,
    output: &std::path::Path,
) -> Result<serde_json::Value> {
    if let Err(error) = validate_output_path(output) {
        return Err(error.into());
    }
    let rendered = match image.render_with_process_version(
        sidecar.recipe(),
        settings,
        sidecar.process_version(),
    ) {
        Ok(rendered) => rendered,
        Err(error) => return Err(error),
    };
    let start = Instant::now();
    let bytes = match rendered.png_bytes() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    let png_encode_ms = start.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .context("cannot create output PNG (existing files are not overwritten)")
    {
        Ok(file) => file,
        Err(error) => return Err(error),
    };
    if let Err(error) = file.write_all(&bytes) {
        return Err(error.into());
    }
    if let Err(error) = file.flush() {
        return Err(error.into());
    }
    let png_write_ms = start.elapsed().as_secs_f64() * 1000.0;
    let output = match output.canonicalize() {
        Ok(value) => value,
        Err(error) => return Err(error.into()),
    };
    Ok(serde_json::json!({
        "revision": sidecar.revision(),
        "render": rendered.metadata,
        "output": {"path": output, "mimeType": "image/png", "bytes": bytes.len()},
        "pngEncodeMs": png_encode_ms,
        "pngWriteMs": png_write_ms,
    }))
}

fn save_recipe(args: RecipeArguments) -> Result<serde_json::Value> {
    let source = match args
        .source
        .canonicalize()
        .context("cannot resolve source image")
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    ensure!(source.is_file(), "source must be an image file");
    let source_path = match args
        .source
        .to_str()
        .context("source path must be valid UTF-8")
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    let sidecar_path = match sidecar_path_for_image(source_path) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    if match sidecar_path.try_exists() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    } {
        ensure!(
            match sidecar_path.canonicalize() {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            } != source,
            "sidecar path must differ from the source image"
        );
    }

    // Always load the current document, including when a complete recipe is
    // supplied, so a malformed existing sidecar cannot be silently replaced.
    let sidecar = match load_edited_sidecar(&args) {
        Ok(sidecar) => sidecar,
        Err(error) => return Err(error),
    };
    if let Some(expected) = args.expected.as_ref() {
        ensure!(
            sidecar.revision() == Some(expected),
            "photo or sidecar changed before save. Reopen the photo."
        );
    }
    // Resolve the reporting path before committing. Reporting cannot undo a write.
    let parent = sidecar_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let destination = parent
        .canonicalize()?
        .join(sidecar_path.file_name().context("missing sidecar name")?);
    let revision = save_sidecar(source_path, &sidecar)?;
    Ok(serde_json::json!({
        "source": {"path": source},
        "recipe": sidecar.recipe(),
        "processVersion": sidecar.process_version(),
        "sidecar": {"path": destination},
        "revision":revision,
        "saved": true,
    }))
}

fn run() -> Result<()> {
    let Some(args) = (match parse_arguments(std::env::args_os().skip(1)) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    }) else {
        println!("{USAGE}");
        return Ok(());
    };
    let result = match args {
        Arguments::Render(args) => match render(args) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        },
        Arguments::SaveRecipe(args) => match save_recipe(args) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        },
        Arguments::Worker(source) => return worker::run(source),
    };
    println!(
        "{}",
        match serde_json::to_string_pretty(&result) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    );
    Ok(())
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    if let Err(error) = run() {
        eprintln!("extents-cli: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn parse(args: &[&str]) -> Result<Option<Arguments>> {
        parse_arguments(args.iter().map(OsString::from))
    }

    fn parse_render(args: &[&str]) -> Result<RenderArguments> {
        match match parse(args) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        } {
            Some(Arguments::Render(args)) => Ok(args),
            _ => anyhow::bail!("expected render arguments"),
        }
    }

    #[test]
    fn accepts_negative_exposure_and_explicit_preview_size() -> Result<()> {
        let args = match parse_render(&[
            "render",
            "photo.ARW",
            "--output",
            "new.png",
            "--exposure-ev",
            "-1.25",
            "--max-long-edge",
            "800",
        ]) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(args.edits.exposure_ev, Some(-1.25));
        assert_eq!(args.settings.size, RenderSize::Fit { max_long_edge: 800 });
        Ok(())
    }

    #[test]
    fn worker_requires_one_explicit_source_and_rejects_render_flags() -> Result<()> {
        assert!(matches!(
            parse(&["worker", "photo.CR3"])?,
            Some(Arguments::Worker(_))
        ));
        for args in [
            vec!["worker"],
            vec!["worker", "a.CR3", "b.CR3"],
            vec!["worker", "a.CR3", "--output", "image.png"],
        ] {
            assert!(parse(&args).is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_requests_before_rendering() {
        for tail in [
            vec!["--exposure-ev", "NaN"],
            vec!["--exposure-ev", "1000"],
            vec!["--max-long-edge", "0"],
            vec!["--unknown", "x"],
            vec!["--output", "other.png"],
            vec!["--full-resolution", "--max-long-edge", "800"],
            vec!["--max-long-edge", "800", "--full-resolution"],
        ] {
            let mut args = vec!["render", "photo.ARW", "--output", "new.png"];
            args.extend(tail);
            assert!(parse(&args).is_err());
        }
        assert!(parse(&["render", "photo.ARW"]).is_err());
        assert!(parse(&["render", "photo.ARW", "--output", "source.ARW"]).is_err());
        assert!(parse(&["inspect", "photo.ARW"]).is_err());
        assert!(parse(&["--help"]).unwrap().is_none());
        assert!(parse(&["render", "--help"]).unwrap().is_none());
    }

    #[test]
    fn supports_full_resolution_and_default_fitted_size() -> Result<()> {
        let full = match parse_render(&[
            "render",
            "photo.ARW",
            "--output",
            "new.png",
            "--full-resolution",
        ]) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(full.settings.size, RenderSize::Full);
        let default = match parse_render(&["render", "photo.ARW", "--output", "new.png"]) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(default.settings, RenderSettings::default());
        Ok(())
    }

    #[test]
    fn save_requires_edits_and_rejects_render_options() -> Result<()> {
        assert!(matches!(
            match parse(&["save-recipe", "photo.CR3", "--recipe", "recipe.json"]) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            Some(Arguments::SaveRecipe(_))
        ));
        for tail in [
            vec![],
            vec!["--exposure-ev", "NaN"],
            vec!["--exposure-ev", "1000"],
            vec!["--exposure-ev", "-1000"],
            vec!["--exposure-ev", "0", "--output", "new.png"],
            vec!["--exposure-ev", "0", "--max-long-edge", "800"],
            vec!["--exposure-ev", "0", "--full-resolution"],
        ] {
            let mut args = vec!["save-recipe", "photo.CR3"];
            args.extend(tail);
            assert!(parse(&args).is_err());
        }
        assert!(match parse(&["save-recipe", "--help"]) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
        .is_none());
        Ok(())
    }

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Result<Self> {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir().join(format!(
                "extents-recipe-{}-{unique}-{sequence}",
                std::process::id()
            ));
            std::fs::create_dir(&directory)?;
            Ok(Self(directory))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn save(source: &Path, options: &[&str]) -> Result<serde_json::Value> {
        let args = [OsString::from("save-recipe"), source.as_os_str().to_owned()]
            .into_iter()
            .chain(options.iter().map(OsString::from));
        match match parse_arguments(args) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        } {
            Some(Arguments::SaveRecipe(args)) => save_recipe(args),
            _ => anyhow::bail!("expected save-recipe arguments"),
        }
    }

    #[test]
    fn same_stem_sources_and_legacy_files_remain_independent() -> Result<()> {
        let folder = Fixture::new()?;
        let raw = folder.0.join("Frame.ARW");
        let jpg = folder.0.join("Frame.jpg");
        let old = folder.0.join("Frame.exts");
        std::fs::write(&raw, b"RAW")?;
        std::fs::write(&jpg, b"JPG")?;
        std::fs::write(&old, b"experimental metadata")?;
        save(&raw, &["--exposure-ev", "1"])?;
        assert_eq!(load_source_sidecar(&jpg)?.recipe().exposure_ev, 0.);
        save(&jpg, &["--exposure-ev", "-2"])?;
        assert_eq!(load_source_sidecar(&raw)?.recipe().exposure_ev, 1.);
        assert_eq!(load_source_sidecar(&jpg)?.recipe().exposure_ev, -2.);
        assert_eq!(std::fs::read(&old)?, b"experimental metadata");
        assert_eq!(std::fs::read(&raw)?, b"RAW");
        assert_eq!(std::fs::read(&jpg)?, b"JPG");
        assert!(save_sidecar(jpg.to_str().unwrap(), &load_source_sidecar(&raw)?).is_err());
        Ok(())
    }

    #[test]
    fn stale_editor_and_preflight_cannot_overwrite_a_newer_save() -> Result<()> {
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.ARW");
        std::fs::write(&photo, b"image")?;
        for ev in ["1", "2"] {
            let snapshot = load_source_sidecar(&photo)?;
            let token = serde_json::to_string(&snapshot.revision())?;
            let result = save(&photo, &["--exposure-ev", ev, "--if-revision", &token])?;
            assert_eq!(
                result["revision"],
                serde_json::to_value(load_source_sidecar(&photo)?.revision())?
            );
            assert!(save_sidecar(photo.to_str().unwrap(), &snapshot).is_err());
            assert!(save(&photo, &["--exposure-ev", "-2", "--if-revision", &token]).is_err());
            assert_eq!(
                load_source_sidecar(&photo)?.recipe().exposure_ev,
                ev.parse::<f32>()?
            );
        }
        Ok(())
    }

    #[test]
    fn replacement_with_same_length_and_mtime_is_rejected() -> Result<()> {
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.ARW");
        std::fs::write(&photo, b"first")?;
        let mtime = photo.metadata()?.modified()?;
        let before = load_source_sidecar(&photo)?;
        std::fs::write(&photo, b"other")?;
        std::fs::File::options()
            .write(true)
            .open(&photo)?
            .set_modified(mtime)?;
        assert!(save_sidecar(photo.to_str().unwrap(), &before).is_err());
        assert!(!folder.0.join("Frame.ARW.exts").exists());
        save(&photo, &["--exposure-ev", "1"])?;
        std::fs::write(&photo, b"first")?;
        assert!(load_source_sidecar(&photo).is_err());
        Ok(())
    }

    #[test]
    fn a_stale_legacy_temp_file_is_preserved_and_does_not_block_saving() -> Result<()> {
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.ARW");
        std::fs::write(&photo, b"first")?;
        let old = folder.0.join(".Frame.ARW.exts.tmp");
        std::fs::write(&old, b"interrupted")?;
        save(&photo, &["--exposure-ev", "1"])?;
        assert_eq!(load_source_sidecar(&photo)?.recipe().exposure_ev, 1.);
        assert_eq!(std::fs::read(&old)?, b"interrupted");
        assert_eq!(std::fs::read(&photo)?, b"first");
        assert_eq!(std::fs::read_dir(&folder.0)?.count(), 3);
        Ok(())
    }

    #[test]
    fn a_busy_writer_blocks_publication_and_releases_on_close() -> Result<()> {
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.ARW");
        std::fs::write(&photo, b"first")?;
        let snapshot = load_source_sidecar(&photo)?;
        let writer = std::fs::File::open(&photo)?;
        writer.try_lock()?;
        let error = save_sidecar(photo.to_str().unwrap(), &snapshot).unwrap_err();
        assert!(error.to_string().contains("another writer"));
        assert_eq!(std::fs::read_dir(&folder.0)?.count(), 1);
        drop(writer);
        save_sidecar(photo.to_str().unwrap(), &snapshot)?;
        assert_eq!(std::fs::read_dir(&folder.0)?.count(), 2);
        assert_eq!(std::fs::read(&photo)?, b"first");
        Ok(())
    }

    #[test]
    fn an_interrupted_writer_cannot_strand_the_lock() -> Result<()> {
        const CHILD: &str = "EXTENTS_TEST_EXIT_DURING_SAVE";
        if std::env::var_os(CHILD).is_some() {
            // The parent supplies an isolated working directory. Simulate an
            // abrupt exit with a partial staging file and no Rust destructors.
            let writer = std::fs::File::open("Frame.ARW")?;
            writer.try_lock()?;
            let mut staged = std::fs::File::create_new("interrupted.tmp")?;
            staged.write_all(b"partial")?;
            std::process::exit(0);
        }
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.ARW");
        std::fs::write(&photo, b"first")?;
        save(&photo, &["--exposure-ev", "1"])?;
        let starting = load_source_sidecar(&photo)?;
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "tests::an_interrupted_writer_cannot_strand_the_lock",
            ])
            .env(CHILD, "1")
            .current_dir(&folder.0)
            .status()?;
        assert!(status.success());
        assert_eq!(std::fs::read(folder.0.join("interrupted.tmp"))?, b"partial");
        assert_eq!(starting.revision(), load_source_sidecar(&photo)?.revision());
        save(&photo, &["--exposure-ev", "-2"])?;
        assert_eq!(load_source_sidecar(&photo)?.recipe().exposure_ev, -2.);
        assert_eq!(std::fs::read(&photo)?, b"first");
        assert_eq!(std::fs::read_dir(&folder.0)?.count(), 3);
        Ok(())
    }

    #[test]
    fn failure_after_staging_cleans_up_and_allows_a_retry() -> Result<()> {
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.ARW");
        std::fs::write(&photo, b"first")?;
        let snapshot = load_source_sidecar(&photo)?;
        let destination = folder.0.join("Frame.ARW.exts");
        std::fs::create_dir(&destination)?;
        let error = save_sidecar(photo.to_str().unwrap(), &snapshot).unwrap_err();
        assert!(error.to_string().contains("regular edit file"));
        assert!(destination.is_dir());
        assert_eq!(std::fs::read_dir(&folder.0)?.count(), 2);
        std::fs::remove_dir(&destination)?;
        save_sidecar(photo.to_str().unwrap(), &snapshot)?;
        assert!(destination.is_file());
        assert_eq!(std::fs::read(&photo)?, b"first");
        assert_eq!(std::fs::read_dir(&folder.0)?.count(), 2);
        Ok(())
    }

    #[test]
    fn only_one_of_two_simultaneous_writers_can_commit() -> Result<()> {
        let folder = Fixture::new()?;
        let photo = folder.0.join("Frame.CR3");
        std::fs::write(&photo, b"first")?;
        let snapshot = load_source_sidecar(&photo)?;
        let barrier = std::sync::Barrier::new(2);
        let winners = std::thread::scope(|scope| {
            let compete = |ev| {
                let mut s = snapshot.clone();
                s.set_recipe(EditRecipe {
                    exposure_ev: ev,
                    ..Default::default()
                })
                .unwrap();
                barrier.wait();
                save_sidecar(photo.to_str().unwrap(), &s).is_ok()
            };
            let a = scope.spawn(move || compete(1.));
            let b = scope.spawn(move || compete(-2.));
            usize::from(a.join().unwrap()) + usize::from(b.join().unwrap())
        });
        assert_eq!(winners, 1);
        assert!(matches!(
            load_source_sidecar(&photo)?.recipe().exposure_ev,
            1. | -2.
        ));
        Ok(())
    }

    #[test]
    fn saved_recipe_round_trips_without_decoding_or_rendering() -> Result<()> {
        let fixture = match Fixture::new() {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let source = fixture.0.join("source.CR3");
        // Deliberately not a decodable RAW: persistence must not invoke decoding.
        let original = b"source bytes must remain untouched";
        match std::fs::write(&source, original) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let recipe_json = fixture.0.join("selected.json");
        match std::fs::write(&recipe_json, br#"{"exposure_ev": -0.75}"#) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let result = match save(&source, &["--recipe", recipe_json.to_str().unwrap()]) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let sidecar_path = sidecar_path_for_image(source.to_str().unwrap())?;
        assert_eq!(result["saved"], true);
        assert_eq!(result["recipe"]["exposure_ev"], -0.75);
        assert_eq!(
            result["source"]["path"],
            match source.canonicalize() {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
            .to_str()
            .unwrap()
        );
        assert_eq!(
            result["sidecar"]["path"],
            match sidecar_path.canonicalize() {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
            .to_str()
            .unwrap()
        );
        let loaded = match load_sidecar(source.to_str().unwrap()) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert_eq!(loaded.recipe().exposure_ev, -0.75);

        // The same recipe-selection path used by a fresh render picks up the save.
        let render = parse_render(&["render", source.to_str().unwrap(), "--output", "unused.png"])?;
        assert_eq!(
            load_edited_sidecar(&render.edits)?.recipe().exposure_ev,
            -0.75
        );
        for _ in 0..2 {
            match save(&source, &["--exposure-ev", "0.5"]) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
            assert_eq!(
                match load_sidecar(source.to_str().unwrap()) {
                    Ok(value) => value,
                    Err(error) => return Err(std::convert::From::from(error)),
                }
                .recipe()
                .exposure_ev,
                0.5
            );
        }
        assert_eq!(
            match std::fs::read(&source) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            original
        );
        assert_eq!(
            match std::fs::read(&recipe_json) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            br#"{"exposure_ev": -0.75}"#
        );
        // Only the source, supplied recipe and sidecar exist; no PNG or temp file.
        assert_eq!(
            match std::fs::read_dir(&fixture.0) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
            .count(),
            3
        );
        Ok(())
    }

    #[test]
    fn invalid_saves_preserve_existing_sidecars_and_source() -> Result<()> {
        let fixture = match Fixture::new() {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let source = fixture.0.join("source.CR3");
        let original = b"source bytes";
        match std::fs::write(&source, original) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        match save(&source, &["--exposure-ev", "-0.75"]) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let sidecar_path = sidecar_path_for_image(source.to_str().unwrap())?;
        let saved = match std::fs::read(&sidecar_path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let recipe_json = fixture.0.join("invalid.json");
        for contents in [
            "not JSON",
            r#"{"exposure_ev":null}"#,
            r#"{"exposure_ev":1,"exposure_ev":2}"#,
            r#"{"white_balance":null,"white_balance":{"mode":"daylight"}}"#,
            r#"{"exposur_ev":1}"#,
            r#"{"exposure_ev": 1000}"#,
            r#"{"exposure_ev": -1000}"#,
        ] {
            match std::fs::write(&recipe_json, contents) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
            assert!(save(&source, &["--recipe", recipe_json.to_str().unwrap()]).is_err());
            assert_eq!(
                match std::fs::read(&sidecar_path) {
                    Ok(value) => value,
                    Err(error) => return Err(std::convert::From::from(error)),
                },
                saved
            );
        }
        assert!(save(&fixture.0.join("missing.CR3"), &["--exposure-ev", "0"]).is_err());
        assert!(save(&fixture.0, &["--exposure-ev", "0"]).is_err());
        assert!(save(&sidecar_path, &["--exposure-ev", "0"]).is_err());
        assert_eq!(
            match std::fs::read(&sidecar_path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            saved
        );

        match std::fs::write(&sidecar_path, b"malformed sidecar") {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        match std::fs::write(&recipe_json, r#"{"exposure_ev": 0.5}"#) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        assert!(save(&source, &["--recipe", recipe_json.to_str().unwrap()]).is_err());
        assert_eq!(
            match std::fs::read(&sidecar_path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            b"malformed sidecar"
        );
        assert_eq!(
            match std::fs::read(&source) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            original
        );
        Ok(())
    }

    #[test]
    fn basic_overrides_persist_a_complete_recipe_and_preserve_other_edits() -> Result<()> {
        let fixture = Fixture::new()?;
        let source = fixture.0.join("source.CR3");
        std::fs::write(&source, b"unchanged RAW")?;
        let result = save(
            &source,
            &[
                "--contrast",
                "25",
                "--highlights",
                "-60",
                "--shadows",
                "70",
                "--whites",
                "-10",
                "--blacks",
                "5",
                "--temperature",
                "28.5",
                "--tint",
                "-16",
                "--saturation",
                "-25",
                "--vibrance",
                "35",
            ],
        )?;
        let recipe: EditRecipe = serde_json::from_value(result["recipe"].clone())?;
        assert_eq!(
            recipe,
            EditRecipe {
                contrast: 25.0,
                highlights: -60.0,
                shadows: 70.0,
                whites: -10.0,
                blacks: 5.0,
                temperature: 28.5,
                tint: -16.0,
                saturation: -25.0,
                vibrance: 35.0,
                ..Default::default()
            }
        );
        save(&source, &["--contrast", "-20"])?;
        let render = parse_render(&["render", source.to_str().unwrap(), "--output", "unused.png"])?;
        assert_eq!(
            load_edited_sidecar(&render.edits)?.recipe(),
            &EditRecipe {
                contrast: -20.0,
                ..recipe.clone()
            }
        );
        let supplied = fixture.0.join("recipe.json");
        std::fs::write(&supplied, serde_json::to_vec(&recipe)?)?;
        let result = save(
            &source,
            &["--recipe", supplied.to_str().unwrap(), "--shadows", "-30"],
        )?;
        assert_eq!(
            serde_json::from_value::<EditRecipe>(result["recipe"].clone())?,
            EditRecipe {
                shadows: -30.0,
                ..recipe
            }
        );
        for field in [
            "--contrast",
            "--highlights",
            "--shadows",
            "--whites",
            "--blacks",
            "--temperature",
            "--tint",
            "--saturation",
            "--vibrance",
        ] {
            for value in ["NaN", "inf", "-101", "101"] {
                assert!(save(&source, &[field, value]).is_err());
            }
            assert!(save(&source, &[field, "1", field, "2"]).is_err());
        }
        assert_eq!(std::fs::read(&source)?, b"unchanged RAW");
        Ok(())
    }

    #[test]
    fn six_control_edits_gain_neutral_defaults_and_future_versions_are_preserved() -> Result<()> {
        let fixture = Fixture::new()?;
        let source = fixture.0.join("source.CR3");
        std::fs::write(&source, b"unchanged RAW")?;
        save(&source, &["--exposure-ev", "-0.75"])?;
        let sidecar_path = sidecar_path_for_image(source.to_str().unwrap())?;
        let mut document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&sidecar_path)?)?;
        document["process_version"] = 1.into();
        document["recipe"] = serde_json::json!({"exposure_ev":-0.75});
        std::fs::write(&sidecar_path, serde_json::to_vec(&document)?)?;
        let legacy = load_sidecar(source.to_str().unwrap())?;
        assert_eq!(legacy.process_version(), ProcessVersion::V1);
        assert_eq!(
            legacy.recipe(),
            &EditRecipe {
                exposure_ev: -0.75,
                ..Default::default()
            }
        );
        save(&source, &["--shadows", "40"])?;
        let current: serde_json::Value = serde_json::from_slice(&std::fs::read(&sidecar_path)?)?;
        assert_eq!(current["process_version"], 1);
        assert_eq!(current["recipe"]["exposure_ev"], -0.75);
        assert_eq!(current["recipe"]["shadows"], 40.0);
        for key in ["version", "process_version"] {
            let mut future = current.clone();
            future[key] = 999.into();
            let bytes = serde_json::to_vec(&future)?;
            std::fs::write(&sidecar_path, &bytes)?;
            assert!(save(&source, &["--contrast", "10"]).is_err());
            if key == "version" {
                let sidecar = serde_json::from_value(future)?;
                assert!(save_sidecar(source.to_str().unwrap(), &sidecar).is_err());
            } else {
                assert!(serde_json::from_value::<Sidecar>(future).is_err());
            }
            assert_eq!(std::fs::read(&sidecar_path)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn process_one_is_the_only_writable_process() {
        let fixture = Fixture::new().unwrap();
        let source = fixture.0.join("source.CR3");
        std::fs::write(&source, b"unchanged RAW").unwrap();
        let saved = save(&source, &["--process-version", "1"]).unwrap();
        assert_eq!(saved["processVersion"], 1);
        for value in ["0", "2", "3", "4", "-1", "v3"] {
            assert!(save(&source, &["--process-version", value]).is_err());
        }
        assert_eq!(
            load_source_sidecar(&source).unwrap().process_version(),
            ProcessVersion::V1
        );
    }

    #[test]
    fn flags_preserve_white_balance_and_whole_recipes_reset_it() {
        let fixture = Fixture::new().unwrap();
        let source = fixture.0.join("source.CR3");
        let file = fixture.0.join("edits.json");
        std::fs::write(&source, b"original").unwrap();
        std::fs::write(&file, r#"{"shadows":18}"#).unwrap();
        let custom = r#"{"mode":"custom","kelvin":4150,"tint":-9.5}"#;
        assert!(parse_white_balance(r#"{"mode":"cloudy","mode":"shade"}"#).is_err());
        let saved = save(&source, &["--white-balance", custom]).unwrap();
        assert_eq!(saved["recipe"]["white_balance"]["kelvin"], 4150.0);
        let flagged = save(&source, &["--exposure-ev", "1"]).unwrap();
        assert_eq!(
            flagged["recipe"]["white_balance"],
            saved["recipe"]["white_balance"]
        );
        let replaced = save(&source, &["--recipe", file.to_str().unwrap()]).unwrap();
        assert!(replaced["recipe"]["white_balance"].is_null());
        assert_eq!(replaced["recipe"]["exposure_ev"], 0.0);
        let both = save(
            &source,
            &[
                "--white-balance",
                "cloudy",
                "--recipe",
                file.to_str().unwrap(),
            ],
        )
        .unwrap();
        assert_eq!(both["recipe"]["white_balance"]["mode"], "cloudy");
        assert_eq!(both["recipe"]["shadows"], 18.0);
        assert!(save(
            &source,
            &[
                "--white-balance",
                r#"{"mode":"custom","kelvin":50001,"tint":0}"#
            ]
        )
        .is_err());
        std::fs::write(&file, r#"{"temperature":22,"white_balance":null}"#).unwrap();
        let legacy = save(&source, &["--recipe", file.to_str().unwrap()]).unwrap();
        assert!(legacy["recipe"]["white_balance"].is_null());
        assert_eq!(legacy["recipe"]["temperature"], 22.0);
    }
}
