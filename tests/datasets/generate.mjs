import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { rgb16Tiff } from "./rgb16.mjs";

const destination = process.argv[2];
if (process.argv.length !== 3 || !destination || destination.startsWith("-")) {
  console.error("Usage: node tests/datasets/generate.mjs <new-directory>");
  process.exit(1);
}

const manifest = JSON.parse(
  readFileSync(new URL("./manifest.json", import.meta.url), "utf8"),
);
const fixture = manifest.fixtures["tiff-rgb16"];
const bytes = rgb16Tiff();
const sha256 = createHash("sha256").update(bytes).digest("hex");
if (bytes.length !== fixture.byteLength || sha256 !== fixture.sha256) {
  throw new Error("Generated TIFF differs from the pinned corpus");
}

// A fresh directory keeps stale edits and unrelated files out of the scan.
mkdirSync(destination);
for (const name of ["tiff-rgb16.tif", "tiff-rgb16.tiff"]) {
  const file = join(destination, name);
  writeFileSync(file, bytes, { flag: "wx" });
  console.log(sha256, file);
}
