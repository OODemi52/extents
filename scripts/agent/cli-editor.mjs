import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, realpath, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { promisify } from "node:util";

const execute = promisify(execFile);

export const RECIPE_FIELD_DESCRIPTIONS = {
  exposure_ev: "Exposure in stops. +1 doubles linear light.",
  contrast: "Positive values increase tonal separation around middle gray.",
  highlights: "Raises or lowers bright regions.",
  shadows: "Raises or lowers dark regions.",
  whites: "Adjusts the bright end of the tonal range.",
  blacks: "Adjusts the dark end of the tonal range.",
  temperature:
    "Legacy warmth relative to the as-shot RAW or encoded raster white balance. Applies without an absolute white_balance. Positive is warmer, negative is cooler.",
  tint: "Legacy tint relative to the source white balance. Applies without an absolute white_balance. Positive adds magenta, negative adds green.",
  saturation: "Overall color intensity. At -100, the output is grayscale.",
  vibrance:
    "Preferentially changes muted colors. Positive values increase their intensity.",
};
export const RECIPE_FIELDS = Object.keys(RECIPE_FIELD_DESCRIPTIONS);
export const WHITE_BALANCE_PRESETS = [
  "as_shot",
  "auto",
  "daylight",
  "cloudy",
  "shade",
  "tungsten",
  "fluorescent",
  "flash",
];

function validateWhiteBalance(white) {
  if (white === null) return null;
  if (!white || typeof white !== "object" || Array.isArray(white))
    throw new Error("Invalid white_balance");
  if (
    WHITE_BALANCE_PRESETS.includes(white.mode) &&
    Object.keys(white).length === 1
  )
    return { mode: white.mode };
  if (
    white.mode === "custom" &&
    Object.keys(white).length === 3 &&
    Number.isFinite(white.kelvin) &&
    white.kelvin >= 2000 &&
    white.kelvin <= 50000 &&
    Number.isFinite(white.tint) &&
    white.tint >= -150 &&
    white.tint <= 150
  ) {
    return { mode: "custom", kelvin: white.kelvin, tint: white.tint };
  }
  throw new Error(
    "Use a white-balance preset or custom Kelvin (2000–50000) and tint (-150–150).",
  );
}

export const RAW_HIGHLIGHT_NOTE =
  "Process version 3 uses surviving Bayer RAW measurements to estimate partially clipped highlight colors. Detail lost in every channel cannot be recovered.";

export function validateRecipe(recipe) {
  if (!recipe || typeof recipe !== "object" || Array.isArray(recipe)) {
    throw new Error("Expected a complete recipe object");
  }
  if (
    Object.keys(recipe).some(
      (key) => key !== "white_balance" && !RECIPE_FIELDS.includes(key),
    ) ||
    RECIPE_FIELDS.some((field) => !Object.hasOwn(recipe, field))
  ) {
    throw new Error(
      `Recipe requires exactly these numeric fields: ${RECIPE_FIELDS.join(", ")}. white_balance is optional.`,
    );
  }
  for (const field of RECIPE_FIELDS) {
    const value = recipe[field];
    if (typeof value !== "number" || !Number.isFinite(value)) {
      throw new Error(`${field} must be a finite number`);
    }
    if (field !== "exposure_ev" && (value < -100 || value > 100)) {
      throw new Error(`${field} must be between -100 and 100`);
    }
  }
  // The Rust recipe validator remains authoritative for exposure's float limits.
  const result = Object.fromEntries(
    RECIPE_FIELDS.map((key) => [key, recipe[key]]),
  );
  if (Object.hasOwn(recipe, "white_balance"))
    result.white_balance = validateWhiteBalance(recipe.white_balance);
  return result;
}

// Rust f32 values may be printed as expanded decimals in reports and short
// decimals in sidecars. Compare their representable values rather than text.
export function recipesEqual(left, right) {
  const a = validateRecipe(left);
  const b = validateRecipe(right);
  if (a.white_balance?.mode !== b.white_balance?.mode) return false;
  if (
    a.white_balance?.mode === "custom" &&
    (Math.fround(a.white_balance.kelvin) !==
      Math.fround(b.white_balance.kelvin) ||
      Math.fround(a.white_balance.tint) !== Math.fround(b.white_balance.tint))
  )
    return false;
  return RECIPE_FIELDS.every((field) => {
    const x = Math.fround(a[field]);
    const y = Math.fround(b[field]);
    return Number.isFinite(x) && Number.isFinite(y) && x === y;
  });
}

async function sidecarSnapshot(path) {
  try {
    const bytes = await readFile(path);
    return { bytes, hash: createHash("sha256").update(bytes).digest("hex") };
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
    return { bytes: null, hash: null };
  }
}

async function sourceSignature(source) {
  const info = await stat(source, { bigint: true });
  if (!info.isFile()) throw new Error("Source must be a regular image file");
  return [info.dev, info.ino, info.size, info.mtimeNs, info.ctimeNs]
    .map(String)
    .join(":");
}

/** A narrow adapter: model arguments never become shell commands or file paths. */
export class CliEditor {
  constructor({ source, directory, cli, maxLongEdge = 1600, signal }) {
    Object.assign(this, { source, directory, cli, maxLongEdge, signal });
  }

  async initialize() {
    // Keep the caller's source location: sidecar lookup must match the CLI/app,
    // including when the caller explicitly chose a symlink location.
    await realpath(this.source);
    this.signature = await sourceSignature(this.source);
    this.sidecarPath = this.source + ".exts";
    this.saveCount = 0;
    this.expectedSidecar = await sidecarSnapshot(this.sidecarPath);
    if (this.expectedSidecar.bytes !== null) {
      await writeFile(
        join(this.directory, "initial-sidecar.json"),
        this.expectedSidecar.bytes,
        { flag: "wx" },
      );
    }
  }

  async assertSourceUnchanged() {
    if ((await sourceSignature(this.source)) !== this.signature) {
      throw new Error(
        "Source image changed during the run; no recipe will be saved",
      );
    }
  }

  async command(args) {
    this.signal?.throwIfAborted();
    const signal = args[0] === "save-recipe" ? undefined : this.signal;
    try {
      const { stdout } = await execute(this.cli, args, {
        timeout: 120_000,
        maxBuffer: 4 * 1024 * 1024,
        signal,
      });
      return JSON.parse(stdout);
    } catch (error) {
      if (signal?.aborted) throw signal.reason;
      // Do not include subprocess environment, request headers or model credentials.
      throw new Error(error.stderr?.trim() || error.message);
    }
  }

  async renderReport({ path, recipePath }) {
    const args = [
      "render",
      this.source,
      "--output",
      path,
      "--max-long-edge",
      String(this.maxLongEdge),
    ];
    if (recipePath) args.push("--recipe", recipePath);
    return this.command(args);
  }

  async render({ id, recipe }) {
    await this.assertSourceUnchanged();
    const path = join(this.directory, `${id}.png`);
    let recipePath;
    if (recipe !== undefined) {
      recipe = validateRecipe(recipe);
      recipePath = join(this.directory, `${id}-request.json`);
      await writeFile(recipePath, JSON.stringify(recipe, null, 2) + "\n", {
        flag: "wx",
      });
    }
    const report = await this.renderReport({ path, recipePath, recipe });
    await this.assertSourceUnchanged();
    if (
      report.output?.mimeType !== "image/png" ||
      report.output.path !== path ||
      !report.render?.width ||
      !report.render?.height
    ) {
      throw new Error("Extents returned an invalid preview report");
    }
    const appliedRecipe = validateRecipe(report.render.recipe);
    if (!report.revision?.source)
      throw new Error("Preview did not identify its source and edit revision");
    this.revision ??= report.revision;
    if (
      report.revision.source !== this.revision.source ||
      report.revision.document !== this.revision.document
    )
      throw new Error(
        "Photo or sidecar changed. Reopen the photo before rendering.",
      );
    await writeFile(
      join(this.directory, `${id}-render.json`),
      JSON.stringify(report, null, 2) + "\n",
      { flag: "wx" },
    );
    return {
      id,
      path,
      recipe: appliedRecipe,
      image: report.render.image,
      pipeline: report.render.pipeline,
      width: report.render.width,
      height: report.render.height,
      colorSpace: report.render.colorSpace,
      ...(report.worker ? { worker: report.worker } : {}),
    };
  }

  async save(preview, signal) {
    signal?.throwIfAborted();
    await this.assertSourceUnchanged();
    const current = await sidecarSnapshot(this.sidecarPath);
    if (current.hash !== this.expectedSidecar.hash) {
      throw new Error(
        "Sidecar changed during the run; refusing to replace another edit",
      );
    }
    if (!this.revision?.source)
      throw new Error("Render the photo before saving an edit");
    const recipe = validateRecipe(preview.recipe);
    // An older rendered preview can still be selected after saving an absolute WB.
    // Pin its legacy mode explicitly so replacement restores that exact preview.
    const savedWhite =
      current.bytes && JSON.parse(current.bytes).recipe?.white_balance;
    const replacement =
      !Object.hasOwn(recipe, "white_balance") && savedWhite
        ? { ...recipe, white_balance: null }
        : recipe;
    const recipePath = join(
      this.directory,
      `save-${String(++this.saveCount).padStart(3, "0")}-recipe.json`,
    );
    await writeFile(recipePath, JSON.stringify(replacement, null, 2) + "\n", {
      flag: "wx",
    });
    signal?.throwIfAborted();
    this.signal?.throwIfAborted();
    try {
      const report = await this.command([
        "save-recipe",
        this.source,
        "--if-revision",
        JSON.stringify(this.revision),
        "--recipe",
        recipePath,
      ]);
      if (report.saved !== true || !recipesEqual(report.recipe, recipe)) {
        throw new Error(
          "Extents did not confirm the selected recipe was saved",
        );
      }
      if (!report.revision || report.revision.source !== this.revision.source)
        throw new Error("Missing native save receipt");
      this.revision = report.revision;
      try {
        const confirmed = await sidecarSnapshot(this.sidecarPath);
        if (
          !confirmed.bytes ||
          !recipesEqual(JSON.parse(confirmed.bytes).recipe, recipe)
        )
          throw new Error("The edit file changed after saving");
        this.expectedSidecar = confirmed;
      } catch (error) {
        // The writer already confirmed the chosen recipe. A later outside
        // write can supersede it. Require a fresh open before editing again.
        this.revision = null;
        report.warnings = [
          "Save confirmed. Reopen to verify the latest edit: " + error.message,
        ];
      }
      return report;
    } catch (error) {
      error.sidecarWriteAttempted = true;
      throw error;
    }
  }
}
