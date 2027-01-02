import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import test from "node:test";
import { crc32, inflateSync } from "node:zlib";

import { generatedFiles, verifyFixture } from "./fixtures.mjs";
import { rgb16Tiff } from "./rgb16.mjs";
import { rgba8Png } from "./rgba8.mjs";

function readJson(name) {
  return JSON.parse(readFileSync(new URL(name, import.meta.url), "utf8"));
}

const manifest = readJson("./manifest.json");
const { matrix } = manifest;
const files = generatedFiles(matrix);
const sha256 = (data) => createHash("sha256").update(data).digest("hex");

test("the matrix distinguishes reference decoding from each Extents stage", () => {
  assert.equal(manifest.$schema, "./manifest.schema.json");
  const schema = readJson(manifest.$schema);
  assert.equal(manifest.schemaVersion, 2);
  assert.deepEqual(schema.properties.schemaVersion.enum, [
    manifest.schemaVersion,
  ]);
  assert.ok(
    Number.isInteger(manifest.corpusVersion) && manifest.corpusVersion > 0,
  );
  const required = schema.definitions.case.properties.stages.required;
  for (const [id, { stages, fixture }] of Object.entries(matrix)) {
    for (const key of required) {
      const label = `${id} ${key}`;
      assert.ok(Object.hasOwn(stages, key), label);
      const { status, evidence } = stages[key];
      assert.ok(["verified", "planned", "unsupported"].includes(status), label);
      if (status === "verified") assert.ok(fixture, label);
      if (status !== "planned") assert.match(evidence, /\S/, label);
    }
  }
  for (const id of ["dng-linear", "raf-xtrans", "dng-monochrome"]) {
    assert.equal(matrix[id].stages.development.status, "unsupported");
  }
});

test("only generated fixtures are emitted, even beside an external record", () => {
  // Metadata only. No public or private camera file is needed for this test.
  const external = {
    ...matrix["dng-linear"],
    fixture: {
      provenance: {
        kind: "external",
        source: "https://example.invalid/fixture",
        creator: "Test author",
        license: "CC0-1.0",
        licenseUrl: "https://example.invalid/fixture/rights",
        retrievedOn: "2027-01-02",
      },
      orientation: 1,
      icc: null,
      byteLength: 1,
      sha256: sha256(Buffer.of(0)),
    },
  };
  assert.equal(
    verifyFixture("dng-linear", external.fixture, Buffer.of(0)),
    external.fixture.sha256,
  );
  assert.throws(
    () => verifyFixture("dng-linear", external.fixture, Buffer.of(1)),
    /pinned/,
  );
  const mixed = generatedFiles({ ...matrix, "dng-linear": external });
  assert.deepEqual(mixed, files);
  assert.deepEqual([...files.keys()].sort(), [
    "png-rgba8.png",
    "tiff-rgb16.tif",
    "tiff-rgb16.tiff",
  ]);
});

test("a changed file pin or unsafe name stops generation", () => {
  const png = matrix["png-rgba8"];
  for (const change of [{ byteLength: 1 }, { sha256: "0".repeat(64) }]) {
    const fixture = { ...png.fixture, ...change };
    assert.throws(() => generatedFiles({ png: { ...png, fixture } }), /pinned/);
  }
  assert.throws(
    () => generatedFiles({ "../png": png }),
    /Invalid fixture name/,
  );
});

const { fixture } = matrix["tiff-rgb16"];
const { expected } = fixture;
const { bytes } = files.get("tiff-rgb16.tif");

test("both TIFF suffixes reproduce the pinned bytes", () => {
  assert.deepEqual(fixture.provenance, {
    kind: "generated",
    generator: "rgb16.mjs",
    license: "MIT",
  });
  assert.deepEqual(matrix["tiff-rgb16"].extensions, ["tif", "tiff"]);
  assert.equal(bytes.length, fixture.byteLength);
  assert.equal(sha256(bytes), fixture.sha256);
  assert.deepEqual(files.get("tiff-rgb16.tiff").bytes, bytes);
  assert.deepEqual(rgb16Tiff(), bytes);
});

// Read through the file's directory, independently of the writer's offsets.
function readChart() {
  assert.equal(bytes.toString("hex", 0, 4), "49492a00");
  const directory = bytes.readUInt32LE(4);
  const count = bytes.readUInt16LE(directory);
  const fields = new Map();
  for (let i = 0; i < count; i++) {
    const entry = directory + 2 + i * 12;
    const tag = bytes.readUInt16LE(entry);
    fields.set(tag, bytes.readUInt32LE(entry + 8));
  }
  assert.equal(bytes.readUInt32LE(directory + 2 + count * 12), 0);
  const width = fields.get(256);
  const height = fields.get(257);
  const offset = fields.get(273);
  const length = fields.get(279);
  assert.equal(length, width * height * 6);
  return {
    fields,
    width,
    height,
    strip: bytes.subarray(offset, offset + length),
  };
}

test("one uncompressed, top-left RGB16 strip preserves all sample bytes", () => {
  const { fields, strip } = readChart();
  assert.equal(matrix["tiff-rgb16"].format, "TIFF");
  assert.equal(matrix["tiff-rgb16"].layout, "RGB16");
  const bits = fields.get(258);
  assert.equal(bytes.toString("hex", bits, bits + 6), "100010001000");
  assert.equal(fields.get(259), 1); // Uncompressed
  assert.equal(fields.get(262), 2); // RGB
  assert.equal(fields.get(274), fixture.orientation);
  assert.equal(fields.get(277), 3); // Channels
  assert.equal(fields.get(278), fields.get(257)); // One strip
  assert.equal(fields.get(284), 1); // Interleaved
  assert.equal(fields.has(34675), false); // ICC
  assert.equal(fixture.icc, null);
  assert.equal(expected.sampleFormat, "rgb48le");
  assert.equal(sha256(strip), expected.sampleSha256);
});

test("TIFF stage expectations fit the source without upscaling", () => {
  const { width, height } = readChart();
  assert.deepEqual(expected.decode, [width, height]);
  assert.equal(fixture.orientation, 1);
  assert.deepEqual(expected.thumbnail, [
    300,
    Math.round((300 * height) / width),
  ]);
  assert.deepEqual(expected.preview, [width, height]);
  assert.equal(expected.processVersion, 1);
  assert.deepEqual(expected.development, [width, height]);
  assert.equal(expected.histogramPixels, width * height);
});

test("corner order, clipping controls and single-code precision survive", () => {
  const { width, height, strip } = readChart();
  function pixel(x, y) {
    const start = (y * width + x) * 6;
    return [0, 2, 4].map((offset) => strip.readUInt16LE(start + offset));
  }
  assert.deepEqual(pixel(0, 0), [65535, 0, 0]);
  assert.deepEqual(pixel(width - 1, 0), [0, 65535, 0]);
  assert.deepEqual(pixel(0, height - 1), [0, 0, 65535]);
  assert.deepEqual(pixel(width - 1, height - 1), [65535, 65535, 0]);
  for (const [x, code] of [
    [100, 0],
    [140, 1],
    [180, 254],
    [220, 255],
  ]) {
    assert.deepEqual(pixel(x, 20), Array(3).fill(code * 257));
  }
  assert.deepEqual(pixel(120, 140), [32768, 32768, 32768]);
  assert.deepEqual(pixel(200, 140), [32769, 32769, 32769]);
  let previous = -1;
  for (let x = 0; x < width; x++) {
    const [r, g, b] = pixel(x, 60);
    assert.ok(r === g && g === b && r > previous, `Gray ramp at x=${x}`);
    previous = r;
    assert.deepEqual(pixel(x, 100), Array(3).fill(x % 2 === 0 ? 8224 : 57311));
  }
});

test("PNG chunk checksums, RGBA samples and visible pixel count match", () => {
  const { format, layout, fixture } = matrix["png-rgba8"];
  assert.equal(format, "PNG");
  assert.equal(layout, "RGBA8");
  assert.deepEqual(fixture.provenance, {
    kind: "generated",
    generator: "rgba8.mjs",
    license: "MIT",
  });
  const { expected } = fixture;
  const { bytes } = files.get("png-rgba8.png");
  assert.equal(bytes.length, fixture.byteLength);
  assert.equal(sha256(bytes), fixture.sha256);
  assert.deepEqual(rgba8Png(), bytes);
  assert.equal(bytes.toString("hex", 0, 8), "89504e470d0a1a0a");

  let offset = 8;
  function readChunk(type) {
    const length = bytes.readUInt32BE(offset);
    const end = offset + 8 + length;
    assert.equal(bytes.toString("ascii", offset + 4, offset + 8), type);
    assert.equal(
      crc32(bytes.subarray(offset + 4, end)),
      bytes.readUInt32BE(end),
    );
    const data = bytes.subarray(offset + 8, end);
    offset = end + 4;
    return data;
  }
  const header = readChunk("IHDR");
  const width = header.readUInt32BE();
  const height = header.readUInt32BE(4);
  assert.deepEqual([width, height], [48, 32]);
  assert.deepEqual([...header.subarray(8)], [8, 6, 0, 0, 0]);
  const rows = inflateSync(readChunk("IDAT"));
  assert.equal(readChunk("IEND").length, 0);
  assert.equal(offset, bytes.length);

  const stride = 1 + width * 4;
  assert.equal(rows.length, height * stride);
  const pixels = [];
  for (let y = 0; y < height; y++) {
    assert.equal(rows[y * stride], 0); // No filtering
    pixels.push(rows.subarray(y * stride + 1, (y + 1) * stride));
  }
  const rgba = Buffer.concat(pixels);
  assert.equal(expected.sampleFormat, "rgba");
  assert.equal(sha256(rgba), expected.sampleSha256);
  const patch = (x, y) => rgba.readUInt32BE(4 * (y * width + x));
  assert.deepEqual(
    [patch(8, 8), patch(24, 8), patch(40, 8)],
    [0xff0000ff, 0xff00ff00, 0x00ff00ff],
  );
  assert.deepEqual(
    [patch(8, 24), patch(24, 24), patch(40, 24)],
    [0x0000ffff, 0x00000080, 0xffff00ff],
  );
  let visible = 0;
  for (let i = 3; i < rgba.length; i += 4) if (rgba[i] > 0) visible++;
  assert.equal(visible, 1280);
  assert.equal(expected.histogramPixels, visible);
  assert.equal(fixture.orientation, 1);
  assert.equal(fixture.icc, null);
  assert.equal(expected.processVersion, 1);
  for (const key of ["decode", "thumbnail", "preview", "development"]) {
    assert.deepEqual(expected[key], [width, height], key);
  }
});
