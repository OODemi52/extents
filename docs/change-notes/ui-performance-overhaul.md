# Editor integration since 0.4.4

**Review snapshot.** This change brings the unified desktop, photographic processing and external editing tools into one application. The starting point is `6877006`. The local checks cover this branch. A merge, release or approval to distribute a build is a separate event.

## What to try first

Use copies of photographs. Put a RAW and JPEG with the same stem in one directory. Open Grid, move to Detail, wait for the preview badge to disappear and set different exposures. Switch back and forth quickly, close and reopen. Each image should keep its own edit. Use a dark scene and a bright sky to try white balance, saturation and the two clipping indicators.

For a short interaction check, zoom the image, toggle Grid and Detail three times, change the panel widths and return to Fit. Switch Frost and Solid in Settings. The image should remain visible and its manual framing should survive the view changes. See [the workspace notes](ui-shell-exploration.md) for detailed checks.

## Decisions and evidence

### 1. Saved edits and compatibility

The editor writes `photo.CR3.exts` and `photo.jpg.exts` independently. An older `photo.exts` stays untouched. If no current edit exists, the desktop can offer a nonzero exposure from a matching exposure-only document with the original path and supported format. Import is explicit. Expanded experimental documents and unrelated files do not qualify. Keep older work and use the originating build to inspect it.

Process 1 defines pixels. The sidecar schema version describes the document. Older six-field **recipes** receive neutral defaults. Replacement recipes reset omitted fields, including absolute white balance. A single CLI flag preserves other settings. Unsupported versions and invalid values are rejected. Same-stem, stale write, malformed input, old-format import and reopen cases are covered in the CLI and browser checks. See [the recipe guide](../experiments/agent-render-loop.md).

### 2. RAW highlights

Normalization records where each sensor channel reached its white level. Demosaicing carries that evidence forward. After applying camera white balance, [recovery](../../src-tauri/src/shaders/development/raw_camera_to_working.wgsl) uses the channels with usable measurements to estimate the clipped ones. If all clip, the result approaches a neutral highlight. It cannot recover missing texture.

The review compared a bright sun at −2.68 and +5 EV, a second backlit photo at maximum saturation and vibrance with Whites at +70, a bright portrait at +5 EV and artificial lights at −2 EV. All five 6000 × 4000 PNGs and decoded RGB arrays matched the earlier local renderer executable. This verifies continuity through integration. It does not establish that every optical halo, clipped edge or difficult hue is resolved.

### 3. White balance and starting exposure

Camera metadata supplies the starting point. The RAW pipeline reports base exposure separately from the photographer's EV. Zero on the slider leaves the base exposure in place. The desktop slider spans ±5 EV. Programmatic edits accept a wider range subject to a positive, finite multiplier. As Shot, Auto, light-source presets, custom Kelvin and tint, and picking a neutral patch are available.

The native test held actual picker responses before UI delivery. A new +1.25 EV edit survived the pick. An earlier pick lost to a later pick, a preset took precedence over a delayed reply and a switch to the other camera discarded the old result. Reopening restored the preset. Preview-only and failed loads keep sampling unavailable.

### 4. Photographic rendering

Both inputs reach a linear Rec.2020 working image. Exposure and global tonal adjustments share a pass. Highlights and shadows use local guidance when active. Saturation and vibrance adjust Oklab chroma before the display curve. Vibrance gives less gain to already vivid colors and warm hues.

The [output stage](../../src-tauri/src/shaders/output_transform.wgsl) converts to display primaries. The RAW view preserves headroom for a luminance and peak-aware photographic shoulder. The direct SDR view fits rendered raster colors to the display range. [Gamut mapping](../../src-tauri/src/shaders/display_gamut.wgsl) controls color excursions. This remains an SDR sRGB presentation path. The program has no user-selectable working or monitor profile in this change.

For Canon CR3 and Sony ARW, a saved edit using Tungsten, +0.65 EV, Highlights −35, Shadows +30, Blacks −8 and Vibrance +12 reopened to the same full-size output as the earlier reference files. The original photo bytes stayed unchanged. The checks cover those inputs and the eight-bit PNG path.

### 5. Import, previews and cache

[Little CMS](../../src-tauri/src/core/image/source/icc.rs) converts supported embedded profiles to linear Rec.2020. Untagged raster files use the sRGB assumption. A failed profile conversion falls back with a warning tied to the selected full photo. Tests include tagged inputs, alpha, malformed profiles and an untagged comparison.

[Preview selection](../../src-tauri/src/core/image/embedded_preview.rs) checks Canon's larger PRVW data or an embedded EXIF JPEG, size and image validity. A missing, undersized or damaged preview can fall back to development. A speculative RAW fallback can yield to visible work. A camera JPEG can differ in color and framing from the developed file. It is a browsing aid. It does not include the latest sidecar edits.

In the two-camera checks, twenty generated JPEGs matched their earlier references byte for byte. The 300 px outputs were 300 × 200. The 800 px outputs were 800 × 533 and 800 × 535. No uniform band was found on either test input. Quarter-turn orientation was tested with **synthetic metadata** on both copies. A naturally rotated camera file remains an open check. The cache key includes processing kind, a generation version, path, modification time and byte length. An in-place change that preserves both timestamps and length can still need a cache refresh.

### 6. Desktop editing and recovery

[The live editor](../../src/features/sidecar/hooks/use-save-active-sidecar.ts) keeps an edit session for one path and joins outstanding saves. A later adjustment remains dirty even if the first save succeeded. The [writer](../../src-tauri/src/core/sidecar/storage.rs) stages and syncs a file in the same directory, takes a cooperative lock on a read-only photo handle, compares the original source and sidecar revisions, then renames. A failed write leaves the previous document in place. Draft recovery validates the saved shape and source. Failed switches keep editing blocked until the photographer resolves the draft.

Ten sandboxed Mac launches exercised clean close, close during save, denied writes, retry, forced interruption, recovery, failed photo switch and reopening. The second photograph received no stray edits. A rescan replay also covered a different photo arriving under the old filename while a save was pending. A lock cannot guarantee exclusive access against unrelated software that ignores it. Windows and network storage require their own checks.

### 7. Scopes

The GPU counts the full display image for the histogram. It ignores fully transparent and nonfinite samples. Other scope views use bounded samples. The clipping indicators can mark a single channel at an endpoint, including blue near zero on a bright yellow object. They are output-channel warnings. They cannot diagnose scene underexposure or RAW sensor clipping. Checkpoint controls stay out of the active workspace pending reliable capture and restoration for the same photo.

### 8. Responsiveness and memory

The thumbnail queue retains the newest 96 speculative paths and uses up to two workers while reserving foreground capacity. Visible requests waiting on a failed or deferred job wake up and can retry. In a 512-item browser replay, the filmstrip requested nearby thumbnails only for its initial position. With prefetch tied to the rendered items, each of three long scrolls requested 30 neighbors on each side after settling. The offscreen active option stayed mounted without expanding that range. This checks request ordering and counts. It does not measure disk or decode speed.

The GPU receives a single channel for Bayer samples. The normalized Bayer intermediate uses two channels. Offscreen readback splits large results into row groups. The 64 MiB staging bound does not cap full-image textures or the final CPU result. A retained worker keeps the source resident and checks for changes before reuse.

| Local development measurement | Earlier | Later |
| --- | ---: | ---: |
| Peak footprint, retained worker before and after compact RAW buffers | 3.02 GB | 1.91 GB |
| Median first 256 px result, three runs | 1460 ms | 776 ms |
| Median subsequent 256 px result, fifteen observations | 48.7 ms | 46.4 ms |
| Two-photo Grid, fresh then reused on new native launch | 759 ms | 88 ms |

The first three rows come from the earlier development benchmark. The last row compares cache conditions in the review executable. It measures decoded thumbnails in the webview while the window was hidden. Full development was still about 3.35 s for Canon and 1.98 s for Sony on the first run. These numbers do not predict foreground latency on another machine.

### 9. Agent proposals

The external agent runner prepares a proposal by default. `--prepare-only` keeps preparation local. A live model run can send rendered pictures to a provider even if saving is disabled. The MCP client is a separate trust boundary. Its four tools share a retained image. Replacing that image invalidates the old handle. Use the [CLI and agent guide](../experiments/agent-render-loop.md) to choose between local, model and MCP workflows.

### 10. Agent saves

The runner requires `--save` to commit a selection. The MCP server uses an explicit `save_candidate` call and can disable persistence with `--no-save`. Cancellation before dispatch blocks a write. A confirmed receipt stays authoritative if later report generation fails. A missing receipt is an uncertain result. Inspect disk before retrying. Offline tests and native adapter replays covered conflicting edits, cancellation, selection and reporting failures. No paid provider was used. A manual slider movement that has yet to reach disk is outside this protocol. Reversible in-app agent editing and blind ranking remain deferred.

## Local verification

Tests ran on an Apple M1 Max with 32 GB of memory, macOS 27.0.1, Node 22.23.1 and Rust 1.95.0. The desktop used a debug Rust build with the production frontend embedded. The Mac bundle used a separate app identifier and a local ad hoc signature. This verifies a review build. Distribution signing and notarization remain separate.

The HTML entry point uses the local application bundle. The previous remote React profiler tag was removed. Tailwind scans the application source and HTML entry point. Changing a review note had been enough to change the generated CSS. The new build excluded seven unused selectors, and the application JavaScript matched after normalizing generated chunk names.

Run from the checkout after `npm ci` and, on macOS, `./scripts/compile-macos-icon.sh`. The browser checks require Chrome or a `CHROME` executable path.

| Check | Result |
| --- | --- |
| `node_modules/.bin/tsc --noEmit` | Passed |
| `node_modules/.bin/eslint .` | Zero errors, 41 warnings. The npm lint shortcut rewrites files. |
| `npm run test:ui` | Production build and 38 browser checks passed. Chrome ran offline with a simulated Tauri bridge. Vite reported a large bundle. |
| `npm run test:agent` | 60 passed using deterministic adapters |
| `npm audit --audit-level=moderate` | Zero reported vulnerabilities at review time |
| `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` | Passed |
| `cargo check --locked --manifest-path src-tauri/Cargo.toml --lib --bins` | Passed |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib --bins` | 35 library and 23 CLI tests passed |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib -- --ignored --test-threads=1` | 28 additional Metal tests passed |
| Local Tauri app bundle | Both executables, six text resources, icon assets and signature verified |

Before the final grid fixes, 47 of 598 sampled browser frames showed no cards. A final pass recorded zero empty frames in 593 samples across twelve transitions. An abrupt large resize briefly clipped the selected row in a separate run. The 512-item native gallery mounted at most 61 items and reached decoded, in-view first and last tiles with Home and End. Browser role and focus checks are partial accessibility evidence. A full VoiceOver pass is outstanding.

An earlier foreground native run verified actual image pixels under Frost and Solid, filmstrip and library drags, Inspector, and Fit → zoom → Fit. A later hidden replay of the signed executable reached a paused filmstrip animation. It could not establish foreground resize behavior. Renderer metadata, DOM geometry and visible pixel checks are separate measurements.

## Where to resume

| Work | Tracking |
| --- | --- |
| Abrupt resize, keyboard and assistive-technology review across platforms | EXT-17, EXT-20, EXT-22, EXT-23 |
| Job scheduling, cancellation, prefetch, cache policy and full-image handoff | EXT-27 through EXT-34 |
| More cameras, natural rotations, oversized textures, minification and channel warnings | EXT-35 through EXT-39 |
| External filesystem changes, disk faults, cross-platform release checks and notices | EXT-40 through EXT-43 |
| Shared render state, export, checkpoints, geometry and persistent state | EXT-44 through EXT-48 |
| Command UX, manual-versus-agent precedence, undo and evaluation | EXT-49 through EXT-52 |
| Pull request automation | EXT-54 |

<details>
<summary>Implementation commits in dependency order</summary>

Commit | Area | Change
--- | --- | ---
[318e9d5](https://github.com/OODemi52/extents/commit/318e9d5a981313208fbfeabb419ef4b2d4b2eed6) | Unified React editor and migration | Grid, Detail, Inspector and the shared provider load together.
[fe6106f](https://github.com/OODemi52/extents/commit/fe6106fbe1238e46ebf6b375de4b7e4111f9f6f7) | Offscreen and storage foundation | Rust provides the same image and file APIs to the desktop and CLI.
[b68fbf7](https://github.com/OODemi52/extents/commit/b68fbf73fdebb7629f9a9d3a2b779ab98ba293de) | Photographic controls | Working-space calculations, tagged raster import, scopes and camera balance are shared.
[37429b6](https://github.com/OODemi52/extents/commit/37429b63b52bd09baf48068a451a13e451193322) | Agent and MCP recipes | Both adapters carry the expanded controls.
[4189b06](https://github.com/OODemi52/extents/commit/4189b06dcd09a792f5b9804884b93389b47812cd) | Lockfile audit | The combined dependencies pass the npm audit.
[db8ab74](https://github.com/OODemi52/extents/commit/db8ab74c8fd500bc8d8954f50359f2a73e6e46e4) | Photo identity | Independent edit files carry the source hash and reject a changed starting revision.
[e449ffb](https://github.com/OODemi52/extents/commit/e449ffb9505b594ccadbe030dd4f58302310551a) | Desktop save ownership | An in-flight save cannot mark a more recent edit clean.
[e57420a](https://github.com/OODemi52/extents/commit/e57420ac19cb29d0579703fdb276235d3ec4fd3c) | Cancellation boundary | Canceling a queued save prevents dispatch.
[8637ede](https://github.com/OODemi52/extents/commit/8637ede1626d995135ace03449335178f24bcdd6) | Process 1 | The selected photographic rendering is the sole supported process.
[f2a408b](https://github.com/OODemi52/extents/commit/f2a408b2af55a75bac2c86a07db5269ba22767ad) | Retained worker | A worker reuses the decoded source and checks for file and edit changes.
[8377b12](https://github.com/OODemi52/extents/commit/8377b12bffbac4f20456bcc10618f523c1c7a04f) | RAW memory use | Single-channel uploads and two-channel Bayer intermediates reduce the working set.
[5341c86](https://github.com/OODemi52/extents/commit/5341c86b97a20169d6d6d7bbb152c3c3b2d26859) | Guarded close | The Tauri capability lets the main window finish closing once saves settle.
[e762fbc](https://github.com/OODemi52/extents/commit/e762fbccd5f2a91a914890176a36e040074baf4f) | Camera previews | Validate the embedded JPEG, orientation and requested size before using the fast path.
[6b15d2c](https://github.com/OODemi52/extents/commit/6b15d2c1de401ad3d694892fd6138311f4931223) | Cooperative writers | Stage, sync, lock, recheck and rename. The OS releases the lock on exit.
[63891bd](https://github.com/OODemi52/extents/commit/63891bd84dedb78ec66be5a1152453199fbc7559) | Proposal defaults | Automatic runs require an explicit save. Confirmed writes survive reporting failures.
[4dfba49](https://github.com/OODemi52/extents/commit/4dfba49d8165ee6aac558d9d8564648a4224aedd) | GPU readback | Transfer a large result in row groups with at most 64 MiB of staging per group.
[37aabd1](https://github.com/OODemi52/extents/commit/37aabd19c3c64c9b12c20dd53fb6eb4408f04785) | Source readiness | Gate controls, white-balance picks, ICC warnings and scopes on the current full image.
[9cc503f](https://github.com/OODemi52/extents/commit/9cc503ff2cef0eff91e4e5bf505bcfd76ead4043) | Recovery and import | Validate drafts and offer a matching legacy exposure for explicit import.
[4edfe70](https://github.com/OODemi52/extents/commit/4edfe70efaaa14f64d7b2478ee9651eee946d069) | Keyboard and filters | Keep typing, editing, selection and the Edited filter with the correct photo.
[a87bcf8](https://github.com/OODemi52/extents/commit/a87bcf857f3b22605bae4f23021a723f6fd5128d) | Frost and Solid | Place the macOS effect beneath the GPU image and retain the floating filmstrip.
[c8cb7af](https://github.com/OODemi52/extents/commit/c8cb7afaa3f0948bb1280c8982febdea83290059) | Desktop replay suite | Exercise navigation, recovery, source readiness and picker ordering together.
[0649e0a](https://github.com/OODemi52/extents/commit/0649e0ac2c28773fbae81b7a374a34797a8de63c) | Gallery geometry | Keep both ends of the grid and filmstrip in view during changes.
[d621607](https://github.com/OODemi52/extents/commit/d6216074bd70667b5767790ce2e430b387c9a1c1) | Viewport synchronization | Pair the measured rectangle with the latest transform for that request.
[7f52da3](https://github.com/OODemi52/extents/commit/7f52da31011290d9ae407a35b20110ec967a9846) | Thumbnail work | Bound speculative work and wake visible waiters on every job exit.
[47ba949](https://github.com/OODemi52/extents/commit/47ba9492c85917b63c803bd8e84dde88d690b66a) | Build isolation | Protect the established annotation database when using a separate bundle identifier.
[ba66d5d](https://github.com/OODemi52/extents/commit/ba66d5d0c7ee36717849c9d5aa1cfd3ea0bc0530) | Same-path replacement | Join a pending save and clear retained image and proxy state on rescan.
[70c3f86](https://github.com/OODemi52/extents/commit/70c3f86d48bdb7541ebd087833555299762a0732) | Packaging | Use one CLI target directory so Tauri discovers the correct executable.
[0180a38](https://github.com/OODemi52/extents/commit/0180a38f0d9f781c450d1b95b5b517783bd2e08c) | Accessible lists | Expose position and set size, and retain the offscreen active option.
[6c2ceb1](https://github.com/OODemi52/extents/commit/6c2ceb1d771c36d4dde923a42056e3109e04c867) | Tool discovery | Make the reset behavior of omitted white balance explicit.
[6c46034](https://github.com/OODemi52/extents/commit/6c46034d8295cb4a5e83c9db0cd37d305e71f18e) | Interrupted grid transitions | Account for scrolling and wrapping before continuing a tile animation.
[ede34fb](https://github.com/OODemi52/extents/commit/ede34fbb048304be32957ead8466ace1626879b4) | Distribution materials | Include the application and Inter license texts alongside existing notices.
[33b45ce](https://github.com/OODemi52/extents/commit/33b45ce046b6ded26f9bc19c07874a08bc148b5e) | Frontend packaging | Remove the remote profiling tag and keep documentation out of the generated styles.
[c1eb889](https://github.com/OODemi52/extents/commit/c1eb8898a643bcf5e232a40876b89317499da870) | Filmstrip prefetch | Request neighbors of the current visible range after scrolling settles.

</details>
