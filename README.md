<div align="center">

# Extents

Extents is a GPU-accelerated, high-performance photo browser and RAW editor built with Rust, `wgpu`, React, and Tauri.

![Extents interface in an earlier release](public/ui-01.png)

</div>

> [!WARNING]
> Extents is under active development and is not yet a production-ready photo editor. Processing behavior, persisted data, and application architecture may change between releases.

## Downloads

> [!IMPORTANT]
> Builds are available from [GitHub Releases](https://github.com/OODemi52/extents/releases). These builds are not currently code-signed or notarized, so macOS and Windows may display security warnings during installation or first launch. Follow the platform-specific instructions included with each release, and only install artifacts published through the official Extents repository.

## Current Capabilities

The [integration notes](docs/change-notes/ui-performance-overhaul.md) describe the changes since 0.4.4 and the limits of the local validation. The screenshot above and released downloads can differ from this branch.

- Browse, search, rate and flag photographs in Grid, Detail and Inspector.
- Adjust exposure, contrast, highlights, shadows, whites, blacks, white balance, saturation and vibrance.
- Check the display histogram, waveform, RGB parade, vectorscope, CIE chromaticity and RGB cube.
- Reopen edits from a file next to the photograph. `photo.CR3.exts` and `photo.jpg.exts` are independent. Keep the originals and the matching edit files together.
- Render a preview or full-size 8-bit sRGB PNG from the [CLI](docs/experiments/agent-render-loop.md). The optional experimental agent tools share the editor's renderer.

## Processing Architecture

The editor can show a camera preview first. Editing becomes available once the full photo and the loaded edit agree on the selected source. The GPU uses linear Rec.2020 with a D65 white point for shared adjustments.

```text
Bayer RAW   → normalization and clipping data → demosaic → white balance and
              clipped-channel recovery → camera-to-working conversion
RGB raster  → embedded profile conversion or sRGB interpretation
Both        → scene adjustments → SDR output transform → presentation or PNG
```

RAW development supports one-plane, 2×2 RGB Bayer sources. The RAW view uses a photographic curve. Previously rendered raster images use direct SDR output. See the [workspace and renderer notes](docs/change-notes/ui-shell-exploration.md) for ownership, caching and transitions.

## Known limits

- Camera-rendered previews can differ from the developed result. They do not represent current slider edits.
- Highlight recovery can suppress false color. Fully clipped detail is lost. Noise reduction, capture sharpening and lens corrections remain future work.
- The desktop has no finished export workflow. The CLI is useful for inspection. Processing and file formats may still change.
- The working image stays at full resolution. Physical memory and GPU texture limits still matter.
- Avoid simultaneous editing in the desktop and the external tools. A check against the saved file cannot see a manual edit that has yet to reach disk.

## Technology

- [Tauri](https://tauri.app/) for the desktop application shell
- [Rust](https://www.rust-lang.org/) for decoding, metadata, persistence, orchestration, and renderer ownership
- [wgpu](https://wgpu.rs/) and WGSL for image development, adjustments, output transforms, and presentation
- [Rawler](https://github.com/dnglab/dnglab) for RAW decoding
- [React](https://react.dev/) and [Vite](https://vite.dev/) for the interface
- [HeroUI](https://heroui.com/) and [Tailwind CSS](https://tailwindcss.com/) for UI components and styling
- SQLite for image annotations and metadata

## Getting Started

The default build uses React and Tauri. For the optional Swift and AppKit editor, see the [native Mac build and review guide](macos/README.md). Both use the Rust photo engine.

### Prerequisites

- [Node.js](https://nodejs.org/) and npm
- [Rust](https://rustup.rs/) 1.89 or later and Cargo
- The [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system

### Run Locally

```sh
git clone https://github.com/OODemi52/extents.git
cd extents
npm ci
# On macOS, generate the native icon before a standalone Cargo or dev build.
if [ "$(uname -s)" = Darwin ]
then
  ./scripts/compile-macos-icon.sh
fi
npm run tauri dev
```

## Contribution

See the [Extents principles](docs/principles.md) for how we design, implement and review changes to the editor.

Extents is not currently accepting external code contributions while its core architecture is changing substantially. Bug reports, reproducible processing issues, and focused feature discussions are welcome through GitHub Issues.

Unsolicited pull requests may be closed without review. This policy will be revisited once the application architecture and contribution process are stable enough to support external changes responsibly.

## License

Extents' original source code is distributed under the MIT License. See [`LICENSE`](LICENSE) for details. Third-party dependencies and bundled components remain subject to their respective licenses. See [`legal/THIRD_PARTY_NOTICES.md`](legal/THIRD_PARTY_NOTICES.md) and [`legal/LICENSING.md`](legal/LICENSING.md) for dependency notices and release-source information.
