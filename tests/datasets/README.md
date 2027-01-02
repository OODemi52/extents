# Extents image corpus v1

Start with the same RGB16 chart under both TIFF extensions. Record the first
stage that fails. A file can appear in Grid and show a camera JPEG even when
the editor cannot develop its sensor data.

## Reproduce a TIFF report

Run from the repository root with Node.js 20 or newer. The tests run in
memory using Node built-ins. The second command creates a fresh directory
outside the checkout. Choose a new path for each run.

```sh
node --test tests/datasets/dataset.test.mjs
node tests/datasets/generate.mjs ../extents-tiff-v1
```

The generator checks the pinned file hash before writing `tiff-rgb16.tif` and
`tiff-rgb16.tiff`. Both files contain the same 320 × 160 image in one
uncompressed little-endian RGB strip. Orientation is 1. Extents assumes sRGB
for this untagged raster. The chart and generator are original synthetic
material under the [repository license](../../LICENSE).

1. Open each file directly, then open the folder. Record the corpus version,
   fixture ID, suffix, host, commit, OS, GPU and texture limit. For each
   stage below, record dimensions or the first error, then repeat with a
   warm cache. Mark preview skipped if full development wins the race.
2. Compare the neutral Process 1 view at 1:1 with a full-size CLI render of
   the same fresh file. A CLI render exercises the shared engine. Check
   discovery, cached JPEGs and presentation in the desktop host.
3. If the file is listed but both derivatives and the CLI fail, capture the
   [TIFF decoder error](../../src-tauri/src/core/image/source/raster.rs).
   If the derivatives succeed, check the full decode and the
   [GPU texture limit](../../src-tauri/src/renderer/input/mod.rs) separately.
   If the control passes, vary one factor per synthetic case, such as LZW
   compression, orientation 6, an ICC profile or a long edge over the limit.
   A truncated file should fail cleanly and leave the next selection usable.

```sh
extents-cli render ../extents-tiff-v1/tiff-rgb16.tif --process-version 1 --full-resolution --output ../neutral-v1.png
```

The [manifest](manifest.json) pins the file and decoded sample SHA-256 values.
`rgb48leSha256` covers top-to-bottom, interleaved RGB with unsigned 16-bit
little-endian samples, before color conversion. An independent decoder can
check it with the following command.

```sh
ffmpeg -v error -xerror -i ../extents-tiff-v1/tiff-rgb16.tif -frames:v 1 -pix_fmt rgb48le -f hash -hash sha256 -
```

## Compatibility matrix

These are expected outcomes at `8a7c4a8`. Only the first row ships in this
corpus. **Existing** identifies project test inputs. **Planned** identifies
missing end-to-end cases. Record pass, fail, skipped or untested per stage.
Sizes are width × height in pixels. Thumbnail and preview are independent
JPEG derivatives with 300 and 800 px long-edge caps, respectively.

| Case | Discovery | Thumbnail | Preview | Source decode | Development |
| --- | --- | --- | --- | --- | --- |
| v1 RGB16 TIFF | Both suffixes by file and folder | 300 × 150 | 320 × 160 | Exact RGB48LE hash | Neutral Process 1, 320 × 160, four corners upright |
| Existing P3 JPEG, EXIF 6 | JPG and JPEG | 51 × 300 | 72 × 420 | Use the primary image over the blue embedded decoy | Rotate once, check against the P3 primary |
| Existing PNG, P3 and gray | PNG | Fit primary | Fit primary | Preserve 16-bit neighbors and alpha | Neutral P3 swatches within 1 code of the pre-JPEG proxy. Invalid ICC shows fallback on the selected file |
| Existing Gray16 and ProPhoto RGBA16 TIFF | TIF and TIFF | Fit primary | Linear gray midpoint gives sRGB code 188 before JPEG | Gray 32768 maps to about 0.5 in linear light | Orientation 6 maps 8 × 24 to 24 × 8. Preserve alpha and signed working color |
| Planned Bayer DNG | DNG | Exercise missing-JPEG fallback | Exercise fallback | Verify CFA, levels, dimensions and crop | Known neutral ramp and highlight patches, crop and rotate once |
| Planned Canon CR3 and Sony ARW | Both extensions | Eligible PRVW or EXIF JPEG | Recheck eligibility at 800 px | Verify sensor dimensions, active area and recommended crop | Compare settled edit and reopened render. Record camera framing and color differences |
| Planned linear RGB DNG, X-Trans RAF or monochrome RAW | Recognized suffix can list | Embedded JPEG may work | Embedded JPEG may work | Record decoder success or specific failure | Reject unsupported layout explicitly. Never treat a proxy as editable |

The [RAW source gate](../../src-tauri/src/core/image/source/raw.rs) requires
one sample per photosite, a 2 × 2 RGB CFA, three color planes and a 3 × 3
camera matrix. Record container decode separately from this gate. For RAW
previews, log the selected embedded image, cache hit or full fallback. Test
a damaged or undersized JPEG and a late reply after switching photos.
A valid camera rendering may differ from the saved edit. Check borders,
landmarks, orientation and missing rows through the switch.

## Pixel checks

- **Geometry and precision.** The corners read red, green, blue and yellow
  in row order. The two bottom grays are 32768 and 32769 before conversion.
  Check their separation before 8-bit output. Exercise EXIF 1–8 on an
  asymmetric variant, including mirrors. For the existing P3 JPEG, both
  cache sizes should have a center within 4 sRGB codes of (213, 115, 34).
- **Banding.** Compare the rising gray ramp (row 60) and alternating
  one-pixel stripes (row 100) at 1:1, two nearby Fit sizes and a matched
  export. Moving stripe patterns suggest minification. Check stable ramp
  steps against decoded values and the full display image.
- **Histogram and clipping.** Independently bin rounded 8-bit sRGB output
  from the same full frame. Exclude zero-alpha and nonfinite samples. Compute
  luma as `floor((2126R + 7152G + 722B + 5000) / 10000)`. Each of the four
  planes totals 51,200 for this opaque chart. Compare drag,
  settle and reopen at the same edit. The top gray patches target 0, 1,
  254 and 255. Check red and blue warnings against actual output endpoints
  at 1:1. Yellow can reach both endpoints across channels while retaining
  color. Record all-channel black/white separately. Toggling warnings
  should preserve the export and counts.

The [raster tests](../../src-tauri/src/core/image/source/raster_tests.rs),
[proxy tests](../../src-tauri/src/core/image/preview_tests.rs) and
[embedded JPEG tests](../../src-tauri/src/core/image/embedded_preview.rs)
supply the first controls. The [ProPhoto test](../../src-tauri/src/renderer/processing_graph/raster_icc_tests.rs)
checks working color on the GPU. The [Bayer test](../../src-tauri/src/renderer/processing_graph/raw_development_tests.rs)
starts at sensor samples. A generated DNG would add container coverage.
The [Mac checks](../../macos/README.md#check-a-change) exercise GPU and
window paths separately. The portable tests cover fixture integrity only.

## Versioning and CC0 masterset plan

Use the offline Node test command above for public CI. The current AppKit
path filter skips dataset-only PRs. Validate the manifest separately with
a Draft 4 [JSON Schema](manifest.schema.json) validator.
Bump `corpusVersion` when fixtures or
expectations change and `schemaVersion` when the contract changes. Preserve
fixture IDs for the same case. Pin the generator revision, input parameters,
hashes, and expected stage results in review.

For an opt-in CC0 masterset, start with a Bayer DNG, a Canon CR3 and a Sony
ARW. Include a naturally rotated frame and a matching camera JPEG. Review
each file's source page, creator, explicit CC0 evidence and metadata before
admission. Record those references, retrieval date, byte size, SHA-256,
camera/layout, orientation, crop and known limitations in a separate
versioned index. Pin each sample individually and verify its checksum before
use. Keep originals outside the repository and use disposable copies with
an isolated cache. Keep private originals, paths, EXIF, sidecars and derived
images out of shared artifacts. Reduce failures to a generated case for CI.
