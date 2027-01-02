import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import test from "node:test";

import { rgb16Tiff } from "./rgb16.mjs";

function readJson(name) {
  return JSON.parse(readFileSync(new URL(name, import.meta.url), "utf8"));
}

const manifest = readJson("./manifest.json");
const fixture = manifest.fixtures["tiff-rgb16"];
const { expected } = fixture;
const bytes = rgb16Tiff();
const sha256 = (data) => createHash("sha256").update(data).digest("hex");

test("the manifest selects the checked-in schema and declares all stages", () => {
  assert.equal(manifest.$schema, "./manifest.schema.json");
  const schema = readJson(manifest.$schema);
  assert.equal(manifest.schemaVersion, 1);
  assert.deepEqual(schema.properties.schemaVersion.enum, [
    manifest.schemaVersion,
  ]);
  assert.ok(
    Number.isInteger(manifest.corpusVersion) && manifest.corpusVersion > 0,
  );
  const stages = schema.definitions.fixture.properties.expected;
  for (const key of stages.required) {
    assert.ok(Object.hasOwn(expected, key), `Missing expectation for ${key}`);
  }
});

test("the generated file matches the versioned manifest", () => {
  assert.deepEqual(fixture.provenance, {
    kind: "generated",
    generator: "rgb16.mjs",
    license: "MIT",
  });
  assert.deepEqual(expected.discovery, ["tif", "tiff"]);
  assert.equal(bytes.length, fixture.byteLength);
  assert.equal(sha256(bytes), fixture.sha256);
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
  assert.equal(fixture.format, "TIFF");
  assert.equal(fixture.layout, "RGB16");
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
  assert.equal(sha256(strip), expected.rgb48leSha256);
});

test("stage expectations fit the source without upscaling", () => {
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
