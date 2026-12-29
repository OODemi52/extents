import assert from "node:assert/strict";
import {
  mkdtemp,
  readFile,
  realpath,
  rm,
  symlink,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { CliEditor, recipesEqual, validateRecipe } from "./cli-editor.mjs";

const revision = { source: "source-bytes", document: null };
const recipe = {
  exposure_ev: -0.5,
  contrast: 20,
  highlights: -40,
  shadows: 30,
  whites: -10,
  blacks: -5,
  temperature: 24.5,
  tint: -10,
  saturation: 7.25,
  vibrance: 35,
};

async function fixture(t, withSidecar = false) {
  const root = await mkdtemp(join(tmpdir(), "extents-cli-editor-test-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const directory = await realpath(root);
  const source = join(directory, "source.CR3");
  const sidecar = join(directory, "source.CR3.exts");
  await writeFile(source, "source bytes");
  if (withSidecar)
    await writeFile(sidecar, '{"original":"byte exact snapshot"}\n');
  const editor = new CliEditor({
    source,
    directory,
    cli: "unused",
    maxLongEdge: 1200,
  });
  await editor.initialize();
  editor.revision = revision;
  return { editor, source, sidecar, directory };
}

test("expanded renderer decimals and short sidecar decimals compare at backend float precision", async (t) => {
  const f = await fixture(t);
  const applied = {
    ...recipe,
    exposure_ev: Math.fround(-0.65),
    contrast: Math.fround(12.3),
  };
  const stored = { ...recipe, exposure_ev: -0.65, contrast: 12.3 };
  assert.equal(recipesEqual(applied, stored), true);
  assert.equal(recipesEqual(applied, { ...stored, exposure_ev: -0.66 }), false);
  assert.equal(recipesEqual(applied, { ...stored, vibrance: 0 }), false);
  f.editor.command = async () => {
    await writeFile(f.sidecar, JSON.stringify({ recipe: stored }));
    return { revision, saved: true, recipe: applied };
  };
  assert.equal((await f.editor.save({ recipe: applied })).saved, true);
});

test("recipe validation requires complete finite values and leaves exposure range to Rust", () => {
  assert.deepEqual(validateRecipe(recipe), recipe);
  assert.equal(
    validateRecipe({ ...recipe, exposure_ev: -10 }).exposure_ev,
    -10,
  );
  const missingTint = { ...recipe };
  delete missingTint.tint;
  for (const invalid of [
    null,
    [],
    {},
    { ...recipe, white_balance: 5 },
    { ...recipe, shadows: 101 },
    { ...recipe, exposure_ev: Infinity },
    { ...recipe, blacks: "0" },
    { ...recipe, temperature: -101 },
    { ...recipe, tint: NaN },
    { ...recipe, saturation: null },
    { ...recipe, vibrance: 101 },
    missingTint,
  ]) {
    assert.throws(() => validateRecipe(invalid));
  }
});

test("white balance is optional for old agents and compared at render precision", () => {
  const custom = { ...recipe, white_balance: { mode: "custom", kelvin: 4650.5, tint: 8.31 } };
  assert.deepEqual(validateRecipe(custom), custom);
  assert.equal(recipesEqual(custom, { ...custom, white_balance: { ...custom.white_balance, tint: Math.fround(8.31) } }), true);
  assert.equal(recipesEqual(custom, recipe), false);
  assert.equal(recipesEqual(recipe, { ...recipe, white_balance: null }), true);
  assert.equal(recipesEqual({ ...recipe, white_balance: { mode: "shade" } }, { ...recipe, white_balance: { mode: "cloudy" } }), false);
  for (const white of [{mode:"bogus"}, {mode:"auto", kelvin:5000}, {mode:"custom", kelvin:1000, tint:0}, {mode:"custom", kelvin:5000}]) {
    assert.throws(() => validateRecipe({...recipe, white_balance:white}));
  }
});

test("the CLI adapter passes absolute recipes as files, never shell interpolation", async (t) => {
  const f = await fixture(t);
  let received;
  f.editor.command = async (args) => {
    received = args;
    const path = args[args.indexOf("--output") + 1];
    return {
      revision,
      output: { path, mimeType: "image/png" },
      render: { recipe, width: 1200, height: 800, colorSpace: "sRGB" },
    };
  };
  const result = await f.editor.render({ id: "001-candidate", recipe });
  assert.deepEqual(received, [
    "render",
    f.source,
    "--output",
    join(f.directory, "001-candidate.png"),
    "--max-long-edge",
    "1200",
    "--recipe",
    join(f.directory, "001-candidate-request.json"),
  ]);
  assert.deepEqual(result.recipe, recipe);
  assert.deepEqual(
    JSON.parse(await readFile(join(f.directory, "001-candidate-request.json"))),
    recipe,
  );
  assert.equal(await readFile(f.source, "utf8"), "source bytes");
});

test("unexpected output destinations are rejected", async (t) => {
  const f = await fixture(t);
  f.editor.command = async () => ({
    output: { path: "/elsewhere.png", mimeType: "image/png" },
    render: { recipe, width: 1200, height: 800 },
  });
  await assert.rejects(
    f.editor.render({ id: "000-baseline" }),
    /invalid preview report/,
  );
});

test("the original sidecar is backed up exactly and concurrent sidecar changes block saving", async (t) => {
  const f = await fixture(t, true);
  assert.equal(
    await readFile(join(f.directory, "initial-sidecar.json"), "utf8"),
    '{"original":"byte exact snapshot"}\n',
  );
  await writeFile(f.sidecar, "new edit from desktop");
  f.editor.command = async () =>
    assert.fail("A changed sidecar must not reach save-recipe");
  await assert.rejects(f.editor.save({ recipe }), /Sidecar changed/);
  assert.equal(await readFile(f.sidecar, "utf8"), "new edit from desktop");
});

test("a newly created sidecar also blocks replacing another writer's edits", async (t) => {
  const f = await fixture(t);
  await writeFile(f.sidecar, "new sidecar");
  await assert.rejects(f.editor.save({ recipe }), /Sidecar changed/);
});

test("source changes block both rendering and saving", async (t) => {
  const f = await fixture(t);
  await writeFile(f.source, "replaced source bytes");
  f.editor.command = async () =>
    assert.fail("A changed source must not invoke the CLI");
  await assert.rejects(
    f.editor.render({ id: "000-baseline" }),
    /Source image changed/,
  );
  await assert.rejects(f.editor.save({ recipe }), /Source image changed/);
});

test("sidecar lookup follows the caller's source location, including a source symlink", async (t) => {
  const f = await fixture(t);
  const alias = join(f.directory, "alias.CR3");
  await symlink(f.source, alias);
  const editor = new CliEditor({
    source: alias,
    directory: f.directory,
    cli: "unused",
  });
  await editor.initialize();
  assert.equal(editor.sidecarPath, join(f.directory, "alias.CR3.exts"));
});

test("a save must confirm the exact recipe; uncertain writes are marked", async (t) => {
  const f = await fixture(t);
  let received;
  f.editor.command = async (args) => {
    received = args;
    await writeFile(f.sidecar, JSON.stringify({ recipe }));
    return { revision, saved: true, recipe };
  };
  assert.equal((await f.editor.save({ recipe })).saved, true);
  assert.deepEqual(received, [
    "save-recipe",
    f.source,
    "--if-revision",
    JSON.stringify(revision),
    "--recipe",
    join(f.directory, "save-001-recipe.json"),
  ]);
  f.editor.command = async () => ({
    saved: true,
    recipe: { ...recipe, exposure_ev: 0 },
  });
  await assert.rejects(
    f.editor.save({ recipe }),
    (error) =>
      error.sidecarWriteAttempted === true &&
      /did not confirm/.test(error.message),
  );
});

test("successive saves accept our own confirmed edits but still reject another writer", async (t) => {
  const f = await fixture(t);
  f.editor.command = async (args) => {
    const saved = JSON.parse(await readFile(args.at(-1), "utf8"));
    await writeFile(f.sidecar, JSON.stringify({ recipe: saved }));
    return { revision, saved: true, recipe: saved };
  };
  await f.editor.save({ recipe });
  const next = { ...recipe, contrast: -10 };
  await f.editor.save({ recipe: next });
  assert.deepEqual(JSON.parse(await readFile(f.sidecar, "utf8")).recipe, next);
  await writeFile(
    f.sidecar,
    JSON.stringify({ recipe: { ...next, shadows: 99 } }),
  );
  await assert.rejects(f.editor.save({ recipe }), /Sidecar changed/);
});
