import { createHash } from "node:crypto";

import { rgb16Tiff } from "./rgb16.mjs";
import { rgba8Png } from "./rgba8.mjs";

// An external source is provenance only. Never fetch URLs or import code
// specified by a manifest.
const generators = new Map([
  ["rgb16.mjs", rgb16Tiff],
  ["rgba8.mjs", rgba8Png],
]);

// The same byte pin applies to a generated file or a separately supplied copy.
export function verifyFixture(id, fixture, bytes) {
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  if (bytes.length !== fixture.byteLength || sha256 !== fixture.sha256) {
    throw new Error(`${id} differs from the pinned corpus`);
  }
  return sha256;
}

export function generatedFiles(matrix) {
  const files = new Map();
  for (const [id, { fixture, extensions }] of Object.entries(matrix)) {
    if (!fixture || fixture.provenance.kind === "external") continue;
    const { kind, generator } = fixture.provenance;
    const generate = generators.get(generator);
    if (kind !== "generated" || !generate) {
      throw new Error(`Unknown generator for ${id}`);
    }

    const bytes = generate();
    const sha256 = verifyFixture(id, fixture, bytes);
    for (const extension of extensions) {
      const name = `${id}.${extension}`;
      if (!/^[a-z][a-z0-9-]*\.[a-z0-9]+$/.test(name)) {
        throw new Error(`Invalid fixture name: ${name}`);
      }
      files.set(name, { bytes, sha256 });
    }
  }
  return files;
}
