import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { generatedFiles } from "./fixtures.mjs";

const destination = process.argv[2];
if (process.argv.length !== 3 || !destination || destination.startsWith("-")) {
  console.error("Usage: node tests/datasets/generate.mjs <new-directory>");
  process.exit(1);
}

const manifest = JSON.parse(
  readFileSync(new URL("./manifest.json", import.meta.url), "utf8"),
);
const files = generatedFiles(manifest.matrix);

// Check all pins before creating a fresh directory. Never reuse old edits.
mkdirSync(destination);
for (const [name, { bytes, sha256 }] of files) {
  const file = join(destination, name);
  writeFileSync(file, bytes, { flag: "wx" });
  console.log(sha256, file);
}
