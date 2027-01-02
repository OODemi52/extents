# Local render and agent tools

The desktop and the CLI use the same processing graph and edit files. The external tools are experimental. Use a disposable copy while testing. To avoid an unsaved desktop edit racing an external writer, switch away from the photo and finish any pending save before using a write command. Reopen the photo after an external change.

## Render without saving edits

Run these commands from the checkout with Rust and a native build toolchain. The [headless build](../../src-tauri/README.md) skips desktop setup and Mac icon generation. Rendering still requires a compatible graphics adapter.

```sh
cargo build --locked --manifest-path src-tauri/Cargo.toml --no-default-features --bin extents-cli
cli=src-tauri/target/debug/extents-cli
photo=/path/to/copy.CR3
run=$(mktemp -d)
"$cli" render "$photo" --exposure-ev 0.5 --highlights -30 \
  --output "$run/preview.png" > "$run/preview.json"
```

Set `cli` to the actual binary if using a custom Cargo target directory. The default preview long edge is 1600 pixels. Choose `--max-long-edge 800` for a smaller inspection or `--full-resolution` for the full output. A render creates a new 8-bit sRGB PNG and prints a JSON receipt. An existing output file is protected. The source image and edit file stay unchanged.

## Patch a setting or replace a recipe

The following inputs have different meanings on a photo previously saved with Tungsten.

| Input to render or save | Result |
| --- | --- |
| `--exposure-ev 1` | Changes exposure. Keeps Tungsten and the other edits. |
| `--recipe neutral.json --exposure-ev 1` with `{}` in the file | Starts from defaults, then sets +1 EV. The old Tungsten setting is gone. |
| `--white-balance null` | Uses the source with the recipe's relative temperature and tint. |
| `--white-balance '{"mode":"custom","kelvin":4600,"tint":12}'` | Selects an absolute white balance. Relative temperature and tint have no effect while the absolute choice is active. |

A recipe file contains the settings object itself. A six-control file is accepted. Missing numeric fields default to zero. A missing or null `white_balance` in a **replacement** selects the source-relative controls. Copy the current `white_balance` field to keep an absolute setting. Individual flags apply last. This integration supports process 1. The sidecar document version is a separate field.

The desktop exposure slider covers −5 to +5 stops. A programmatic value must yield a finite, positive single-precision multiplier. Other numeric recipe controls are in −100 to +100. Absolute custom white balance accepts 2000–50000 K and tint from −150 to +150. See [the shared Rust recipe](../../src-tauri/src/core/editing/recipe.rs) and [white balance validation](../../src-tauri/src/core/editing/white_balance.rs).

## Save a reviewed result

This command **writes the edit file** for the earlier example. It uses Node to read the opaque revision from the preview receipt. Keep the same photo and adjustment arguments.

```sh
revision=$(node -e 'console.log(JSON.stringify(require(process.argv[1]).revision))' "$run/preview.json")
"$cli" save-recipe "$photo" --exposure-ev 0.5 --highlights -30 \
  --if-revision "$revision"
```

The writer stores `copy.CR3.exts` alongside `copy.CR3`. If the photo or saved edit has changed since rendering, reload and review a fresh result. Omitting `--if-revision` starts from the saved edit at command invocation. Each actual write stages a new file, checks the source and edit revision under a cooperative lock, then renames the staged file. A failed temporary write leaves the previous edit intact. See [the storage implementation](../../src-tauri/src/core/sidecar/storage.rs).

## Agent and MCP boundaries

Install JavaScript dependencies with `npm ci` and build the CLI first. Each example accepts `--cli` to supply another executable.

```sh
node scripts/agent-edit.mjs "$photo" --instruction "Preserve detail in the sky" \
  --cli "$cli" --prepare-only
node scripts/extents-mcp.mjs --cli "$cli" --no-save
```

- **Prepare locally.** `--prepare-only` renders the saved baseline and produces local artifacts without contacting a model or updating a sidecar.
- **Ask for a proposal.** Omitting `--prepare-only` invokes the OpenAI adapter. Configure `EXTENTS_AGENT_MODEL` or `--model` and supply `OPENAI_API_KEY` in the environment. The adapter sends the photographic instruction, rendered previews and editing context to the provider. `--no-save` controls sidecar writes only. Review the run's `review.html` and, if selected, `selected-recipe.json`. Treat the run directory as private. The runner defaults to a proposal. `--save` opts into writing the chosen result.
- **Connect a trusted MCP client.** The second example starts a local stdio server. The client can see source paths, artifact paths, errors and images, and may pass them to its own model. A connection owns one image. `open_image` replaces its handle. `inspect_image` returns state, `render_candidate` takes all ten numeric settings plus optional white balance, and `save_candidate` selects a rendered preview. The server normally permits that explicit save. With `--no-save`, selection produces review artifacts only.
- **Retain a source.** `extents-cli worker` reads newline-delimited JSON for one source. The adapters reuse the decoded photo and compare its identity and the current sidecar. `--one-shot` on the runner reopens it for each preview. Canceling queued work prevents it from starting. Once a write is dispatched, its receipt determines what reached disk. A missing receipt leaves the outcome uncertain. Reopen before deciding whether to retry.

The [runner](../../scripts/agent/runner.mjs) and [MCP service](../../scripts/agent/mcp-editor.mjs) keep separate policies. The desktop has no integrated agent undo transaction yet. A proposal and a confirmed save are separate events.

## Checks

`npm run test:agent` uses offline fixtures. The [integration report](../change-notes/ui-performance-overhaul.md) also covers native CLI, worker and adapter tests. A successful fixture run establishes ordering and file behavior. It says nothing about a live model's photographic judgment.
