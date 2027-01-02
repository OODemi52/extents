# Rust engine and window hosts

Run from the repository root to build and test the library and [CLI](../docs/experiments/agent-render-loop.md) without a window host.

```sh
cargo build --locked --manifest-path src-tauri/Cargo.toml --no-default-features --lib --bin extents-cli
cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --lib --bin extents-cli
```

| Cargo selection | Window and runtime |
| --- | --- |
| `--no-default-features` | No window. The CLI and library use the shared Rust engine and Tokio tasks. |
| `--no-default-features --features appkit --lib` on macOS | [Swift](../macos/README.md) lends a Metal layer to the Rust bridge. Rust checks thread ownership with `objc2`. |
| Default (`desktop`) | [Tauri](../README.md#prerequisites) supplies the window, commands and async runtime. If both features are enabled, desktop still takes precedence. |

## Where the boundary runs

`extents-cli render` and `worker` use [OffscreenImage](src/renderer/offscreen.rs), which creates a GPU device and queue without a surface. The decoder, processing graph, readback, recipe validation and [sidecar writer](src/core/sidecar/storage.rs) stay shared. Rendering still needs a compatible adapter. On Mac, wgpu still uses Metal and the `objc` crate. Saving a recipe does not initialize the GPU.

Both window hosts use [presentation](src/renderer/presentation/mod.rs) for the active photo, window surface, viewer and frame scheduling. Presentation and offscreen rendering both depend on the shared GPU context and processing graph. Keep those shared modules independent of presentation so they can run headless.

Add window-only modules inside `presentation`. The [renderer root](src/renderer/mod.rs) gates that module and re-exports its public types at their existing paths, including `renderer::RendererManager`. Live checkpoint capture depends on that manager. The [checkpoint database](src/core/db/checkpoints.rs) remains available without it. The Tauri webview's Mac background material uses the direct Rust bindings to AppKit and QuartzCore.

## Before retiring Tauri

- Move the remaining host decisions out of shared code. These include task dispatch in `lib.rs`, cache location and identity in `core/cache/manager.rs`, and the active renderer dependency in `core/inspection/checkpoints.rs`. Keep both window lifetimes explicit during the transition.
- Verify the replacement host can open existing libraries, preserve edits, ratings and checkpoints, recover pending saves, and interoperate with CLI writes. Check keyboard and VoiceOver access, GPU output and interaction latency on supported hardware.
- Decide support for each shipping platform and preserve a reproducible reference for the legacy editor. Validate packaging, updates, signing and licensing separately before changing the default host, build scripts or release workflows.
