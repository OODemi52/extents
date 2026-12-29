import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { parseArguments } from "../agent-edit.mjs";
import { runAgent } from "./runner.mjs";

const neutral = {
  exposure_ev: 0,
  contrast: 0,
  highlights: 0,
  shadows: 0,
  whites: 0,
  blacks: 0,
  temperature: 0,
  tint: 0,
  saturation: 0,
  vibrance: 0,
};

const call = (name, args, id = "call-1") => ({
  calls: [{ id, name, arguments: JSON.stringify(args) }],
});
const render = (recipe) =>
  call("render_candidate", { recipe, reason: "Open the dark foreground." });
const finish = (id = "000-baseline", summary = "Keep this result.") =>
  call("finish", { preview_id: id, summary });

async function fixture(t, script = [], overrides = {}) {
  const root = await mkdtemp(join(tmpdir(), "extents-runner-test-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const events = [];
  const saved = [];
  const rendered = [];
  const options = {
    source: join(root, "source.CR3"),
    directory: join(root, "run"),
    instruction: "Open the shadows, retaining the sky.",
    model: "fixture-model",
    // Keep the write path enabled for the cancellation and receipt tests.
    save: true,
  };
  const dependencies = {
    model: {
      async respond(event) {
        events.push(event);
        const next = script.shift();
        assert.ok(next, "Unexpected extra model request");
        return typeof next === "function" ? next(event) : next;
      },
    },
    createEditor({ directory }) {
      return {
        async initialize() {},
        async assertSourceUnchanged() {},
        async render({ id, recipe = neutral }) {
          rendered.push({ id, recipe });
          const path = join(directory, `${id}.png`);
          await writeFile(path, "fixture PNG", { flag: "wx" });
          return {
            id,
            path,
            recipe: { ...recipe },
            width: 80,
            height: 60,
            colorSpace: "sRGB",
            image: { sourceKind: "RAW", width: 800, height: 600 },
          };
        },
        async save(preview) {
          saved.push(preview);
          return { saved: true, recipe: preview.recipe };
        },
        ...overrides,
      };
    },
  };
  return { options, dependencies, events, saved, rendered };
}

test("preserves the selected, previously inspected recipe, even when it is not the last candidate", async (t) => {
  const first = { ...neutral, exposure_ev: -0.5, shadows: 40 };
  const second = { ...neutral, exposure_ev: -1, shadows: 70 };
  const f = await fixture(t, [
    render(first),
    render(second),
    finish("001-candidate"),
  ]);
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.status, "completed");
  assert.equal(result.saved, true);
  assert.equal(result.steps, 3);
  assert.deepEqual(
    f.saved.map((p) => p.recipe),
    [first],
  );
  assert.deepEqual(result.previews[0].recipe, neutral);
  assert.equal(f.events[1].preview.id, "001-candidate");
  assert.deepEqual(f.events[1].reply.recipe, first);
  assert.equal(f.events[2].preview.id, "002-candidate");
  assert.deepEqual(
    JSON.parse(await readFile(join(result.directory, "selected-recipe.json"))),
    first,
  );
  assert.equal(
    JSON.parse(await readFile(join(result.directory, "result.json")))
      .selectedPreviewId,
    "001-candidate",
  );
  const review = await readFile(join(result.directory, "review.html"), "utf8");
  assert.match(review, /000-baseline.png/);
  assert.match(review, /001-candidate.png/);
  assert.doesNotMatch(review, /002-candidate.png/);
});

test("preparation renders the saved baseline without calling a model or saving edits", async (t) => {
  const f = await fixture(t);
  delete f.dependencies.model;
  const result = await runAgent(
    { ...f.options, prepareOnly: true },
    f.dependencies,
  );
  assert.equal(result.status, "prepared");
  assert.equal(result.saved, false);
  assert.equal(result.steps, 0);
  assert.equal(f.rendered.length, 1);
  assert.equal(f.saved.length, 0);
});

test("a default run keeps the proposed edit for review without writing a sidecar", async (t) => {
  const proposal = { ...neutral, shadows: 25 };
  const f = await fixture(t, [render(proposal), finish("001-candidate")]);
  delete f.options.save;
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.status, "completed");
  assert.equal(result.saved, false);
  assert.equal(f.saved.length, 0);
  assert.equal(result.selectedPreviewId, "001-candidate");
  assert.deepEqual(
    JSON.parse(await readFile(join(result.directory, "selected-recipe.json"))),
    proposal,
  );
  assert.match(
    await readFile(join(result.directory, "review.html"), "utf8"),
    /001-candidate.png/,
  );
});

test("a completed no-save run retains its selected recipe locally", async (t) => {
  const f = await fixture(t, [finish()]);
  const result = await runAgent({ ...f.options, save: false }, f.dependencies);
  assert.equal(result.status, "completed");
  assert.equal(result.saved, false);
  assert.equal(f.saved.length, 0);
  assert.deepEqual(
    JSON.parse(await readFile(join(result.directory, "selected-recipe.json"))),
    neutral,
  );
});

test("the turn limit leaves edits unsaved rather than assuming the last candidate is final", async (t) => {
  const f = await fixture(t, [render({ ...neutral, contrast: 20 })]);
  const result = await runAgent({ ...f.options, maxSteps: 1 }, f.dependencies);
  assert.equal(result.status, "limit_reached");
  assert.equal(result.saved, false);
  assert.equal(f.saved.length, 0);
  await assert.rejects(
    readFile(join(result.directory, "selected-recipe.json")),
    { code: "ENOENT" },
  );
});

test("invalid recipe and unseen selection errors are returned to the model for correction", async (t) => {
  const f = await fixture(t, [
    render({ ...neutral, shadows: 101 }),
    (event) => {
      assert.equal(event.reply.ok, false);
      assert.match(event.reply.error, /shadows/);
      assert.equal(event.preview, undefined);
      return finish("not-rendered");
    },
    (event) => {
      assert.equal(event.reply.ok, false);
      assert.match(event.reply.error, /rendered in this run/);
      return finish();
    },
  ]);
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.status, "completed");
  assert.equal(f.rendered.length, 1);
  assert.equal(f.saved[0].id, "000-baseline");
});

test("failed renders have distinct filenames when a later request succeeds", async (t) => {
  const f = await fixture(t, [
    render({ ...neutral, contrast: 10 }),
    render({ ...neutral, shadows: 20 }),
    finish("002-candidate"),
  ]);
  const createEditor = f.dependencies.createEditor;
  f.dependencies.createEditor = (options) => {
    const editor = createEditor(options);
    const originalRender = editor.render;
    editor.render = async (request) => {
      const preview = await originalRender(request);
      if (request.id === "001-candidate")
        throw new Error("GPU render failed after output creation");
      return preview;
    };
    return editor;
  };
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.status, "completed");
  assert.match(f.events[2].preview.path, /002-candidate.png$/);
  assert.equal(f.saved[0].id, "002-candidate");
});

test("unknown tools and extra recipe keys cannot invoke unoffered capabilities", async (t) => {
  const f = await fixture(t, [
    call("exec", { command: "unexpected" }),
    render({ ...neutral, path: "/other/image" }),
    finish(),
  ]);
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.status, "completed");
  assert.match(f.events[1].reply.error, /Unknown tool/);
  assert.match(f.events[2].reply.error, /exactly/);
  assert.equal(f.rendered.length, 1);
});

test("provider failure and ambiguous multiple calls cannot save edits", async (t) => {
  for (const response of [
    () => {
      throw new Error("Provider unavailable");
    },
    { calls: [...finish().calls, ...finish().calls] },
  ]) {
    const f = await fixture(t, [response]);
    const result = await runAgent(f.options, f.dependencies);
    assert.equal(result.status, "failed");
    assert.equal(result.saved, false);
    assert.equal(f.saved.length, 0);
  }
});

test("cancellation after a model reply prevents a final sidecar write", async (t) => {
  const controller = new AbortController();
  const f = await fixture(t, [
    () => {
      controller.abort(new Error("Stopped"));
      return finish();
    },
  ]);
  const result = await runAgent(
    { ...f.options, signal: controller.signal },
    f.dependencies,
  );
  assert.equal(result.status, "cancelled");
  assert.equal(result.saved, false);
  assert.equal(f.saved.length, 0);
});

test("source conflicts prevent completion even in no-save mode", async (t) => {
  const f = await fixture(t, [finish()], {
    async assertSourceUnchanged() {
      throw new Error("Source changed");
    },
  });
  const result = await runAgent({ ...f.options, save: false }, f.dependencies);
  assert.equal(result.status, "failed");
  assert.equal(result.saved, false);
});

test("the renderer is closed after both successful and failed agent runs", async (t) => {
  for (const response of [
    finish(),
    () => {
      throw new Error("Provider failure");
    },
  ]) {
    let closed = 0;
    const f = await fixture(t, [response], {
      async close() {
        closed++;
      },
    });
    await runAgent(f.options, f.dependencies);
    assert.equal(closed, 1);
  }
});

test("an unconfirmed final write is reported as unknown, not falsely as unchanged", async (t) => {
  const f = await fixture(t, [finish()], {
    async save() {
      throw Object.assign(new Error("Save confirmation lost"), {
        sidecarWriteAttempted: true,
      });
    },
  });
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.status, "failed");
  assert.equal(result.saved, null);
  assert.match(result.error, /confirmation lost/);
});

test("the local review escapes user and model text", async (t) => {
  const f = await fixture(t, [
    finish("000-baseline", '<img src=x onerror="alert(1)">'),
  ]);
  const result = await runAgent(
    { ...f.options, instruction: "<script>alert(1)</script>" },
    f.dependencies,
  );
  const review = await readFile(join(result.directory, "review.html"), "utf8");
  assert.doesNotMatch(review, /<script>|<img src=x/);
  assert.match(review, /&lt;script&gt;/);
  assert.match(review, /&lt;img src=x/);
});

test("invalid runner configuration and existing output directories fail before editing", async (t) => {
  const f = await fixture(t);
  for (const options of [
    { maxSteps: 0 },
    { maxSteps: 31 },
    { maxSteps: NaN },
    { maxLongEdge: 4097 },
    { maxLongEdge: 0.5 },
    { instruction: " " },
  ])
    await assert.rejects(
      runAgent({ ...f.options, ...options }, f.dependencies),
    );
  await assert.rejects(runAgent(f.options), /model connection/);
  await runAgent({ ...f.options, prepareOnly: true }, f.dependencies);
  await assert.rejects(
    runAgent({ ...f.options, prepareOnly: true }, f.dependencies),
    { code: "EEXIST" },
  );
});

test("CLI saves require --save and reject conflicting write instructions", () => {
  const args = ["photo.CR3", "--instruction", "Lift shadows"];
  assert.equal(parseArguments(args).save, false);
  assert.equal(parseArguments([...args, "--no-save"]).save, false);
  assert.equal(parseArguments([...args, "--save"]).save, true);
  for (const flags of [
    ["--save", "--no-save"],
    ["--no-save", "--save"],
    ["--save", "--save"],
  ])
    assert.throws(() => parseArguments([...args, ...flags]), /--save/);
});

test("CLI flags are explicit and reject accidental or unknown options", () => {
  assert.equal(parseArguments(["--help"]), null);
  const args = parseArguments([
    "photo.CR3",
    "--instruction",
    "Moodier",
    "--model",
    "fixture",
    "--no-save",
    "--max-steps",
    "4",
    "--prepare-only",
  ]);
  assert.equal(args.source, "photo.CR3");
  assert.equal(args.save, false);
  assert.equal(args.maxSteps, 4);
  assert.equal(args.prepareOnly, true);
  assert.match(args.cli, /extents-cli/);
  for (const flags of [
    ["--unknown"],
    ["--model"],
    ["--instruction", "x", "--instruction", "y"],
    ["--instruction", "x", "other.CR3"],
  ])
    assert.throws(() => parseArguments(["photo.CR3", ...flags]));
});

test("a result file collision after an agent save returns the receipt", async (t) => {
  const f = await fixture(t, [finish()], {
    async save({ recipe }) {
      await writeFile(join(f.options.directory, "result.json"), "existing", {
        flag: "wx",
      });
      return { saved: true, recipe };
    },
  });
  const result = await runAgent(f.options, f.dependencies);
  assert.equal(result.saved, true);
  assert.equal(result.status, "completed");
  assert.match(result.warnings[0], /Result file/);
  assert.equal(
    await readFile(join(f.options.directory, "result.json"), "utf8"),
    "existing",
  );
});
