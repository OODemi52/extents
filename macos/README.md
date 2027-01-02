# Extents on Mac

The optional AppKit editor puts the window, inspector, filmstrip and Metal photo surface under one layout owner. It shares the Rust engine with the default React and Tauri app. The two builds can coexist. The native build is for local review.

**Use copies of photos.** The native editor autosaves real `.exts` files beside the originals. Opening the same path in either build uses the same edit file. The review bundle has its own settings, cache, ratings and checkpoints under `local.extents.review.appkit`. Earlier builds with that identifier share these stores. Keep a backup of the originals **and** their sidecars.

## Build and open

On a Mac with the macOS SDK, Swift 6 and Rust 1.89 or later, run these commands at the repository root. The app targets macOS 14 or newer. The scripts use the compiler and SDK selected by `xcrun`. They work from Zed's terminal and need neither an Xcode project nor npm.

```sh
bash macos/build.sh
open "src-tauri/target/appkit/release/Extents AppKit.app"
```

An optional argument to `build.sh` selects the destination `.app` path. The default build directory is `src-tauri/target/appkit`, overridable with `CARGO_TARGET_DIR`. The script builds the Rust library with `--no-default-features --features appkit --lib`, links Swift against it, adds the icon and notices, and verifies the ad hoc signature. This produces one app executable for the host architecture. The normal Tauri build, CLI and release workflows keep their existing entry points.

## A short tour from the UI to disk

| Start here | Responsibility |
| --- | --- |
| [Main.swift](Main.swift) and [Application.swift](Sources/Application.swift) | Launch, native window, command routing and safe quit. The title bar and blank header allow window dragging. Controls and the photo own their gestures. |
| [Workspace.swift](Sources/Workspace.swift) | A persistent tree of views. The main actor computes the panel and canvas frames together. A display link drives changes to the panel extent. |
| [Stage.swift](Sources/Stage.swift) and [Placement.swift](Sources/Placement.swift) | Keep one Metal layer. Resize, Fit, zoom and pan send presentation geometry in physical pixels. They leave the edit recipe alone. |
| [Library.swift](Sources/Library.swift) and [Gallery.swift](Sources/Gallery.swift) | Track selection by imported ID. Draw visible grid and filmstrip items. [LibraryWrites.swift](Sources/LibraryWrites.swift) serializes ratings, flags and checkpoint writes. |
| [EditingSession.swift](Sources/EditingSession.swift) and [Editing.swift](Sources/Editing.swift) | Group a gesture for undo, keep the latest pending edit and autosave after 750 ms. Before switching photos or quitting, finish outstanding work. |
| [Engine.swift](Sources/Engine.swift), [Extents.h](Extents.h) and [apple/](../src-tauri/src/apple/) | Call Rust off the main thread. Import establishes photo IDs. A fresh selection token and an edit serial identify the only document a completion may update. |
| [document.rs](../src-tauri/src/apple/document.rs) and [storage.rs](../src-tauri/src/core/sidecar/storage.rs) | Compare the source and the expected sidecar revision before publication. An older completion only acknowledges its own snapshot. |

Swift and Rust share one process. The C bridge starts the editor, imports local selections, handles typed requests and releases replies. Swift lends the request bytes for one call and copies the reply before releasing it. Paths enter through import. Edits name the active selection. Full-resolution textures stay with Rust and wgpu. Swift retains the layer for the process lifetime. A second window would need its own engine and lifetime design.

Treat this as a trusted in-process interface. Validation and limits catch stale requests and malformed data. A bad pointer, abort or decoder fault can still affect the whole process. Distribution needs its own sandbox and file-access review, signing, notarization and updated licensing review.

## Inspect local operations

Diagnostics are off by default. For a developer session, launch the review executable with the flag below and use disposable copies of photos. Ordinary autosaves and cache writes still happen.

```sh
EXTENTS_LOCAL_DIAGNOSTICS=1 "src-tauri/target/appkit/release/Extents AppKit.app/Contents/MacOS/ExtentsAppKit"
```

Open **Extents AppKit → Local Diagnostics…** to see a snapshot of the latest 128 completed import, select, preview, develop and save calls, newest first. Close and reopen the sheet to refresh. Launch again without the flag to disable recording.

Each row joins Swift and Rust by a process-local call number. Times are elapsed microseconds. **Queue** runs from submission to the start of encoding, including input checks and import path preparation. **Rust** covers the synchronous call through reply serialization. **Total** includes both plus Swift encoding and decoding. A dash means no matching Rust measurement. These timings do not measure display latency. Calls can finish out of order.

Only operation and outcome codes, call numbers and durations enter the ring. It excludes paths, image data, metadata, document IDs, edits and error strings. A failed save can appear as `sidecar`. It cannot reveal which file failed or why. Frames, adjustments, thumbnails and scopes produce no rows.

There is no background sampler, diagnostic file, upload or report. The buffer disappears on quit or crash. An unfinished call leaves no row. Crash reporting, sharing and usage analytics are separate from this tool.

## Check a change

```sh
bash macos/check.sh
bash macos/check.sh --gpu
bash macos/check.sh --window
bash macos/check.sh --diagnostics
```

The first command type-checks the full Swift editor and the window test entry point, then runs Swift value and ordering checks and the native Rust library tests. The [Mac CI job](../.github/workflows/appkit.yml) also builds the review bundle and checks its dependencies. The remaining commands need local hardware. The GPU suite runs the ignored renderer tests. The window check needs a logged-in graphical session and creates two disposable PNGs in a temporary home. It links the editor sources to a separate test entry point. It checks a 25-point drag while the Exposure slider moves, focus, selection, saves, panel reversals, conflict recovery and quit. It sends app-local events and checks layout geometry. It cannot measure the frames delivered to a physical display.

The diagnostics probe also needs a logged-in Mac. It runs the same window executable in four fresh homes, with recording off, on, on and off. Compare repeated runs on the same machine.

- Each run imports 12 generated 640 × 420 PNGs, requests a thumbnail for each, selects each photo, waits for each new preview before full development, changes exposure 60 times and saves. The process footprint and logical writes include renderer and cache activity. The probe then samples idle CPU and writes for one second.
- It checks redaction, a save conflict and retry, and invalid requests. A separate batch of 512 stale requests measures ring eviction and writes without image work.
- It times the first grid load and seven reloads until all thumbnails are ready, clearing the in-memory thumbnail cache between loads. Disk caches are warm. Each of 11 photo switches ends when the requested photo is editable. These checks report per-run medians and poll readiness at 1 ms intervals.

For hands-on review, open a copied folder with **⌘O**. Try these workflows.

1. In Detail, pull either diagonal corner slowly, then reverse quickly. Watch Info and the inspector edge. Toggle Adjustments with **E** during the drag. The photo should recover its aspect and placement at rest. Check that the saved sidecar stays byte-identical.
2. With Exposure focused, try End, an arrow and Undo. Change photos rapidly and return. Try two different photos with the same filename. Confirm the edit stays attached to the right original.
3. In a disposable folder, change an existing sidecar externally while the photo is open, then edit locally. The warning offers **Keep Editing**, **Retry Save** and **Discard and Reopen**. Only choose discard if you intend to lose the unsaved local draft.
4. Try assigning a rating and immediately quitting. Reopen that photo and check the rating. Repeat with a checkpoint and check its preview.

## Review scope

This is an additional host. Existing releases still use the unified React shell. The native library panel lists imported locations. The expandable folder browser, slider styling, zoom animation and other interaction details still need a separate parity review. Before adoption, check foreground pointer routing, VoiceOver, multi-display scaling, representative RAW folders and recovery after an abrupt exit. Preserve the Rust recipe and CLI contracts when adding features.
