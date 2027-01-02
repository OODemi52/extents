# Extents RAW and raster compatibility matrix

A photograph can appear in Grid and show a camera JPEG even when the editor
cannot develop the sensor data. Use the [versioned matrix](manifest.json)
to locate the first failing stage. Corpus v2 has 12 cases across seven formats.
The first two provide reproducible files. The other ten specify coverage still
needed, including cases with existing Rust test inputs.

## Coverage at `8a7c4a8`

**Verified** means the named check ran on pinned bytes. Only independent
reference decoding has run here. **Unsupported** identifies a known layout
restriction in the engine. **Planned** applies to every other cell, including
dimensions and behaviors shown as targets. A fixture hash or an existing unit
test alone cannot establish desktop support.

| Case | Reference decode | Discovery | Thumbnail | Preview | Extents decode | Development |
| --- | --- | --- | --- | --- | --- | --- |
| TIFF RGB16 | **Verified** RGB48LE | tif, tiff | 300 × 150 | 320 × 160 | 16-bit neighbors | 320 × 160 upright |
| PNG RGBA8 | **Verified** RGBA | png | 48 × 32 on white | 48 × 32 on white | Straight alpha | 48 × 32, alpha preserved |
| JPEG Display P3, EXIF 6 | Planned | jpg, jpeg | 51 × 300 | 72 × 420 | Oriented primary | Rotate once, match P3 swatch |
| PNG Display P3 | Planned | png | 8 × 1 | 8 × 1 | Preserve alpha | Match pre-JPEG proxy within 1 code |
| TIFF linear Gray16 | Planned | tif, tiff | 2 × 1 | 2 × 1 | Gray 32768 ≈ 0.5 linear | Midpoint near sRGB 188 |
| TIFF ProPhoto RGBA16 | Planned | tif, tiff | 24 × 8 | 24 × 8 | Apply EXIF 6 once | Keep signed color and alpha |
| DNG Bayer, no JPEG | Planned | dng | RAW fallback | RAW fallback | CFA and levels | Check ramp, crop and highlights |
| Canon CR3 Bayer | Planned | cr3 | PRVW or fallback | PRVW or fallback | Sensor dimensions | Match active area and saved crop |
| Sony ARW Bayer | Planned | arw | EXIF or fallback | EXIF or fallback | Sensor dimensions | Match crop, rotate once |
| DNG linear RGB | Planned | dng | Check embedded | Check embedded | Record decoder result | **Unsupported** multi-sample |
| RAF X-Trans | Planned | raf | Check embedded | Check embedded | Record decoder result | **Unsupported** 6 × 6 CFA |
| DNG monochrome | Planned | dng | Check embedded | Check embedded | Record decoder result | **Unsupported** no CFA |

[Discovery](../../src-tauri/src/apple/library.rs) checks suffixes. The
[cache](../../src-tauri/src/core/cache/generator.rs) makes separate JPEGs
capped at 300 and 800 pixels on the long edge without upscaling. For RAW,
record [container decode](../../src-tauri/src/core/image/source/decode.rs)
before the [development gate](../../src-tauri/src/core/image/source/raw.rs).
The gate requires one sample per photosite, a 2 × 2 RGB CFA, three color
planes and a 3 × 3 camera matrix. An unsupported layout should produce a
specific error and leave the next selection usable.

## Reproduce the first two cases

Use [Node.js 20.15 or 22.2+](https://nodejs.org/api/zlib.html#zlibcrc32data-value)
from the repository root. Tests run offline in memory. Generation checks all
file pins before creating a fresh directory. It skips cases without fixtures
and all external sources. Use a new path for each run.

```sh
node --test tests/datasets/dataset.test.mjs
node tests/datasets/generate.mjs ../extents-corpus-v2
```

1. **TIFF** — Open the identical `tiff-rgb16.tif` and `tiff-rgb16.tiff`
   directly and by folder. Each file has one little-endian uncompressed RGB
   strip. The four corners in row order are red, green, blue and yellow.
   Check 32768 and 32769 in the bottom grays before 8-bit output. If both
   derivatives and the CLI fail, capture the [raster decoder error](../../src-tauri/src/core/image/source/raster.rs).
   If only the full view fails, check source import and the
   [GPU texture limit](../../src-tauri/src/renderer/input/mod.rs). Change
   one factor at a time next, such as compression, rotation, ICC or size.
2. **PNG** — Open `png-rgba8.png` the same way. The middle patches are
   transparent magenta above black with alpha 128. At the JPEG encoder input
   expect white and gray 127 respectively. Check the full source separately
   for alpha 0 and 128. None of the 256 transparent pixels should trigger
   clipping or contribute to the full display histogram.
3. **Both** — These untagged rasters use the sRGB fallback and upright
   orientation. Compare a fresh neutral Process 1 CLI render at full size
   with the settled editor at 1:1. Save a small exposure edit on a disposable
   copy, reopen and compare that same recipe. Check cold and warm caches.
   Mark a preview skipped if the full image wins the race.

```sh
extents-cli render ../extents-corpus-v2/tiff-rgb16.tif --process-version 1 --full-resolution --output ../neutral-tiff.png
extents-cli render ../extents-corpus-v2/png-rgba8.png --process-version 1 --full-resolution --output ../neutral-png.png
```

For independent verification, compare each digest with `fixture.expected.sampleSha256`
before color conversion. Samples are interleaved in row order, RGB16
little-endian for TIFF and straight RGBA8 for PNG.

```sh
ffmpeg -v error -xerror -i ../extents-corpus-v2/tiff-rgb16.tif -frames:v 1 -pix_fmt rgb48le -f hash -hash sha256 -
ffmpeg -v error -xerror -i ../extents-corpus-v2/png-rgba8.png -frames:v 1 -pix_fmt rgba -f hash -hash sha256 -
```

## What to record

Record corpus version, case ID, suffix, commit, host, OS, GPU and texture
limit. For each stage record pass, fail, skipped or untested, along with
dimensions, first error and the reproduction command. Keep these observations
separate from the matrix targets.

- **Color and orientation.** Use the [profiled raster tests](../../src-tauri/src/core/image/source/raster_tests.rs)
  and [ProPhoto GPU test](../../src-tauri/src/renderer/processing_graph/raster_icc_tests.rs).
  Exercise EXIF 1–8 including mirrors. For the [P3 JPEG control](../../src-tauri/src/core/image/preview_tests.rs),
  both cache centers should be within four sRGB codes of (213, 115, 34).
  A blue result identifies the embedded decoy. Check invalid-profile fallback.
- **Banding and clipping.** Compare TIFF ramp row 60 and one-pixel stripes
  on row 100 at 1:1, two nearby Fit sizes and matched export. Moving stripe
  patterns suggest minification. Compare [warnings](../../src-tauri/src/shaders/presentation.wgsl)
  at 1:1 with actual output codes over the 0, 1, 254 and 255 gray controls.
  Expect blue at 0 and red at 255. Yellow can hit both endpoints across
  channels. Toggling warnings must preserve export and histogram counts.
- **Display histogram.** Bin rounded 8-bit sRGB values from the same frame,
  skipping nonfinite and zero-alpha samples. The [GPU scopes](../../src-tauri/src/shaders/display_scopes.wgsl)
  use `floor((2126R + 7152G + 722B + 5000) / 10000)` for luma. Each plane
  should total 51,200 for TIFF or 1,280 for PNG. Compare drag, settle and reopen.
- **RAW handoff.** Identify [camera JPEG](../../src-tauri/src/core/image/embedded_preview.rs),
  cache hit or full fallback for each derivative. Test a damaged or undersized
  JPEG and a late response after switching photos. Compare borders, landmarks,
  orientation and color as the camera view gives way to the saved edit.
  Compare the settled frame with the reopened edit. The [Bayer test](../../src-tauri/src/renderer/processing_graph/raw_development_tests.rs)
  starts at sensor samples and leaves container coverage open.

## Provenance and versioning

The [Draft 4 schema](manifest.schema.json) separates a planned case from
an admitted `fixture`. A verified stage requires a pinned fixture and evidence.
Unsupported stages cite the engine restriction. Both kinds of fixture pin
`byteLength`, file `sha256`, orientation and ICC. Use
[`verifyFixture`](fixtures.mjs) on supplied bytes before testing.

- **Generated** records name a local generator and the [MIT license](../../LICENSE).
  Pin the reference dimensions, sample format and sample hash even when
  development is unsupported. Use the offline Node test above for public CI.
  Validate the manifest separately against the schema. The current AppKit
  workflow skips dataset-only changes.
  [Native checks](../../macos/README.md#check-a-change) cover GPU and window paths separately.
- **External** records require an HTTPS source page, creator, license,
  `licenseUrl` documenting rights and `retrievedOn`. Pin only reviewed files.
  Specify only known expectations, such as preview size on an unsupported RAW.
  Keep original bytes outside the repository, use disposable copies and an
  isolated cache, and exclude personal paths, EXIF, sidecars and derived images
  from shared artifacts. Reduce failures to generated CI cases.

Bump `corpusVersion` for fixture or expectation changes and `schemaVersion`
when the contract changes. Preserve IDs for the same case.

## Opt-in CC0 masterset

The [RawSpeed masterset](https://darktable-org.github.io/rawspeed/ReferenceSampleArchive.html#masterset) snapshot
`fa8e81b` from 2026-12-27 contains **40 image paths totaling 1,107,738,443 bytes**
by public metadata. The [checksum job](https://github.com/darktable-org/rawspeed/actions/runs/52068270328/job/160996874224)
reported 40 distinct paths ending in `: OK`. Each path matched exactly once
in the [Fornax manifest](https://github.com/Glatzel/fornax/blob/ec6198ae35136f9597f0873ad1863980b2e6041b/crates/decoder-tracker/data/manifest.csv)
and [LibRaw test index](https://github.com/sdcb/Sdcb.LibRaw.TestData/blob/02263d361b36cd8d45b397ef1cd0a2e5567d7b99/docs/rpu_results.tsv).
The CSV `size` and second TSV field agreed for every path before summing.
The total excludes repository and cache overhead. No image was retrieved.

The snapshot includes five DNGs and three ARWs, with no CR3. Review one
Bayer DNG and one ARW for layout, crop and per-file CC0 evidence. Source a
Canon CR3 separately with the same review. Include a rotated frame and a
matching camera JPEG. No external sample has been admitted to this corpus.
