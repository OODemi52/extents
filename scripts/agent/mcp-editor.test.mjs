import assert from "node:assert/strict";
import {
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { InMemoryTransport } from "@modelcontextprotocol/sdk/inMemory.js";

import {
  createMcpServer,
  MAX_MCP_PNG_BYTES,
  parseMcpArguments,
} from "../extents-mcp.mjs";
import { McpEditingService } from "./mcp-editor.mjs";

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
const tinyPng = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jY1sAAAAASUVORK5CYII=",
  "base64",
);

async function fixture(t, options = {}, overrides = {}) {
  const root = await mkdtemp(join(tmpdir(), "extents-mcp-test-"));
  const editors = [];
  const saves = [];
  let activeRenders = 0;
  const service = await McpEditingService.create(
    { directory: join(root, "artifacts"), ...options },
    {
      createEditor({ directory, source }) {
        const editor = {
          source,
          closed: false,
          async initialize() {},
          async assertSourceUnchanged() {},
          async render({ id, recipe = neutral }) {
            assert.equal(activeRenders++, 0, "Renders must be serialized");
            try {
              await new Promise((done) => setTimeout(done, 2));
              const path = join(directory, `${id}.png`);
              await writeFile(path, tinyPng, { flag: "wx" });
              return {
                id,
                path,
                recipe: { ...recipe },
                width: 1,
                height: 1,
                colorSpace: "sRGB",
                image: { sourceKind: "RAW", width: 6000, height: 4000 },
              };
            } finally {
              activeRenders--;
            }
          },
          async save(preview) {
            saves.push({ source, recipe: preview.recipe });
            return { saved: true, recipe: preview.recipe };
          },
          async close() {
            this.closed = true;
          },
          ...overrides,
        };
        editors.push(editor);
        return editor;
      },
    },
  );
  const server = createMcpServer(service);
  const client = new Client({ name: "extents-test-client", version: "1" });
  const [clientTransport, serverTransport] =
    InMemoryTransport.createLinkedPair();
  await server.connect(serverTransport);
  await client.connect(clientTransport);
  t.after(async () => {
    await client.close();
    await server.close();
    await service.close();
    await rm(root, { recursive: true, force: true });
  });
  const call = (name, args) => client.callTool({ name, arguments: args });
  const opened = await call("open_image", {
    source: join(root, "source.CR3"),
    instruction: "Open shadows while keeping the sky.",
  });
  assert.equal(opened.isError, undefined);
  return {
    service,
    client,
    call,
    opened,
    imageId: opened.structuredContent.image_id,
    editors,
    saves,
    root,
  };
}

test("MCP discovery advertises four tools with complete recipe schemas and image results", async (t) => {
  const f = await fixture(t);
  const tools = (await f.client.listTools()).tools;
  assert.deepEqual(tools.map((tool) => tool.name).sort(), [
    "inspect_image",
    "open_image",
    "render_candidate",
    "save_candidate",
  ]);
  const schema = tools.find((tool) => tool.name === "render_candidate")
    .inputSchema.properties.recipe;
  assert.deepEqual(new Set(schema.required), new Set(Object.keys(neutral)));
  assert.match(
    schema.properties.white_balance.description,
    /Omission or null resets white balance to the source/,
  );
  for (const field of ["temperature", "tint", "saturation", "vibrance"]) {
    assert.equal(schema.properties[field].minimum, -100);
    assert.equal(schema.properties[field].maximum, 100);
  }
  assert.equal(f.opened.content[1].type, "image");
  assert.equal(f.opened.content[1].mimeType, "image/png");
  assert.ok(Buffer.from(f.opened.content[1].data, "base64").equals(tinyPng));
  assert.deepEqual(f.opened.structuredContent.initial_recipe, neutral);
});

test("MCP saves a selected earlier preview and exposes the confirmed recipe", async (t) => {
  const f = await fixture(t);
  const first = {
    ...neutral,
    exposure_ev: -0.5,
    shadows: 40,
    temperature: 16,
    tint: -11,
    saturation: 3,
    vibrance: 20,
    white_balance: { mode: "custom", kelvin: 4300, tint: -10 },
  };
  const second = { ...neutral, contrast: 50 };
  const candidate = await f.call("render_candidate", {
    image_id: f.imageId,
    recipe: first,
    reason: "Open foreground detail.",
  });
  await f.call("render_candidate", {
    image_id: f.imageId,
    recipe: second,
    reason: "Compare stronger contrast.",
  });
  const saved = await f.call("save_candidate", {
    image_id: f.imageId,
    preview_id: candidate.structuredContent.preview.preview_id,
    summary: "Prefer the first candidate.",
  });
  assert.equal(saved.isError, undefined);
  assert.equal(saved.structuredContent.last_save_confirmed, true);
  assert.deepEqual(
    f.saves.map((p) => p.recipe),
    [first],
  );
  const inspected = await f.call("inspect_image", { image_id: f.imageId });
  assert.deepEqual(
    inspected.structuredContent.last_confirmed_saved_recipe,
    first,
  );
  assert.equal(
    inspected.structuredContent.selected_preview_id,
    "001-candidate",
  );
  const result = JSON.parse(
    await readFile(
      join(saved.structuredContent.artifacts_directory, "result.json"),
      "utf8",
    ),
  );
  assert.equal(result.selectedPreviewId, "001-candidate");
});

test("opening a new image releases the previous worker and rejects stale handles", async (t) => {
  const f = await fixture(t);
  const next = await f.call("open_image", {
    source: join(f.root, "other.ARW"),
  });
  assert.notEqual(next.structuredContent.image_id, f.imageId);
  assert.equal(f.editors[0].closed, true);
  const stale = await f.call("render_candidate", {
    image_id: f.imageId,
    recipe: neutral,
    reason: "Stale request",
  });
  assert.equal(stale.isError, true);
  assert.match(stale.content[0].text, /handle is not loaded/);
  assert.equal(f.saves.length, 0);
});

test("invalid control values and unrendered preview IDs cannot save another recipe", async (t) => {
  const f = await fixture(t);
  for (const recipe of [
    { ...neutral, shadows: 101 },
    { exposure_ev: 0 },
    { ...neutral, saturation: 101 },
    { ...neutral, hue: 5 },
  ]) {
    const invalid = await f.call("render_candidate", {
      image_id: f.imageId,
      recipe,
      reason: "Invalid fixture",
    });
    assert.equal(invalid.isError, true);
  }
  const invalid = await f.call("save_candidate", {
    image_id: f.imageId,
    preview_id: "../../other",
    summary: "Invalid fixture",
  });
  assert.equal(invalid.isError, true);
  assert.equal(f.saves.length, 0);
});

test("concurrent requests are serialized and receive unique candidate filenames", async (t) => {
  const f = await fixture(t);
  const replies = await Promise.all(
    [10, 20, 30].map((shadows) =>
      f.call("render_candidate", {
        image_id: f.imageId,
        recipe: { ...neutral, shadows },
        reason: "Concurrent fixture",
      }),
    ),
  );
  assert.deepEqual(
    replies.map((r) => r.structuredContent.preview.preview_id),
    ["001-candidate", "002-candidate", "003-candidate"],
  );
});

test("no-save mode creates an escaped comparison without persisting", async (t) => {
  const f = await fixture(t, { save: false });
  const saved = await f.call("save_candidate", {
    image_id: f.imageId,
    preview_id: "000-baseline",
    summary: "<script>fixture</script>",
  });
  assert.equal(saved.structuredContent.last_save_confirmed, false);
  assert.equal(f.saves.length, 0);
  const review = await readFile(
    join(saved.structuredContent.artifacts_directory, "review.html"),
    "utf8",
  );
  assert.match(review, /&lt;script&gt;/);
  assert.doesNotMatch(review, /<script>/);
});

test("failed save confirmation records uncertainty and returns an MCP tool error", async (t) => {
  const f = await fixture(
    t,
    {},
    {
      async save() {
        throw Object.assign(new Error("Confirmation lost"), {
          sidecarWriteAttempted: true,
        });
      },
    },
  );
  const result = await f.call("save_candidate", {
    image_id: f.imageId,
    preview_id: "000-baseline",
    summary: "Save fixture",
  });
  assert.equal(result.isError, true);
  const record = JSON.parse(
    await readFile(
      join(f.service.current.record.directory, "result.json"),
      "utf8",
    ),
  );
  assert.equal(record.saved, null);
  assert.equal(record.status, "failed");
});

test("closing the MCP service releases its current editor", async (t) => {
  const f = await fixture(t);
  await f.service.close();
  assert.equal(f.editors[0].closed, true);
  await assert.rejects(
    f.service.inspectImage({ image_id: f.imageId }),
    /closing/,
  );
});

test("a failed later save does not claim that the new selection was saved", async (t) => {
  const f = await fixture(t);
  await f.call("save_candidate", {
    image_id: f.imageId,
    preview_id: "000-baseline",
    summary: "First save",
  });
  f.editors[0].save = async () => {
    throw new Error("Sidecar changed");
  };
  const candidate = await f.call("render_candidate", {
    image_id: f.imageId,
    recipe: { ...neutral, contrast: 10 },
    reason: "Second selection",
  });
  const failed = await f.call("save_candidate", {
    image_id: f.imageId,
    preview_id: candidate.structuredContent.preview.preview_id,
    summary: "Second save",
  });
  assert.equal(failed.isError, true);
  assert.equal(f.service.current.record.saved, false);
  assert.deepEqual(f.service.current.record.lastSavedRecipe, neutral);
});

test("changed sources block inspection and saving", async (t) => {
  const f = await fixture(t);
  f.editors[0].assertSourceUnchanged = async () => {
    throw new Error("Source changed");
  };
  assert.equal(
    (await f.call("inspect_image", { image_id: f.imageId })).isError,
    true,
  );
  assert.equal(
    (
      await f.call("save_candidate", {
        image_id: f.imageId,
        preview_id: "000-baseline",
        summary: "Changed fixture",
      })
    ).isError,
    true,
  );
  assert.equal(f.saves.length, 0);
});

test("oversized image results report a useful tool error instead of exceeding stdio limits", async (t) => {
  const f = await fixture(t);
  const preview = f.service.current.record.previews[0];
  await writeFile(preview.path, Buffer.alloc(MAX_MCP_PNG_BYTES + 1));
  const reply = await f.call("inspect_image", { image_id: f.imageId });
  assert.equal(reply.isError, true);
  assert.match(reply.content[0].text, /smaller max_long_edge/);
});

test("MCP arguments reject unknown, duplicate, and missing flags", () => {
  assert.equal(parseMcpArguments(["--help"]), null);
  assert.equal(
    parseMcpArguments(["--no-save", "--max-long-edge", "1000"]).maxLongEdge,
    1000,
  );
  for (const args of [["--unknown"], ["--cli"], ["--no-save", "--no-save"]])
    assert.throws(() => parseMcpArguments(args));
});

test("a real SDK cancellation before dequeue prevents the save", async (t) => {
  const f = await fixture(t);
  let release, queued, aborted;
  const gate = new Promise((r) => {
    release = r;
  });
  const queuedCall = new Promise((r) => {
    queued = r;
  });
  const cancelled = new Promise((r) => {
    aborted = r;
  });
  f.service.enqueue(() => gate);
  const save = f.service.saveCandidate.bind(f.service);
  f.service.saveCandidate = (args, signal) => {
    assert.ok(signal);
    signal.addEventListener("abort", () => aborted(), { once: true });
    queued();
    return save(args, signal);
  };
  const ctl = new AbortController();
  const response = f.client.callTool(
    {
      name: "save_candidate",
      arguments: {
        image_id: f.imageId,
        preview_id: "000-baseline",
        summary: "Cancel before saving",
      },
    },
    undefined,
    { signal: ctl.signal },
  );
  try {
    await queuedCall;
    ctl.abort(new Error("withdrew approval"));
    await assert.rejects(response, /withdrew approval/);
    await cancelled;
  } finally {
    release();
  }
  await f.service.queue;
  assert.equal(f.saves.length, 0);
  assert.equal(f.service.current.record.selectedPreviewId, undefined);
});

test("an abort during source preflight does not dispatch a write", async (t) => {
  const f = await fixture(t);
  const ctl = new AbortController();
  f.editors[0].assertSourceUnchanged = async () =>
    ctl.abort(new Error("cancelled during preflight"));
  await assert.rejects(
    f.service.saveCandidate(
      { image_id: f.imageId, preview_id: "000-baseline", summary: "cancel" },
      ctl.signal,
    ),
    /cancelled during preflight/,
  );
  assert.equal(f.saves.length, 0);
});

for (const stage of ["save_started", "adapter preflight"])
  test(`cancelling at ${stage} preserves the last selected recipe and receipt`, async (t) => {
    const f = await fixture(t);
    const image = { image_id: f.imageId };
    const first = await f.service.saveCandidate({
      ...image,
      preview_id: "000-baseline",
      summary: "Keep baseline",
    });
    const directory = first.info.artifacts_directory;
    const candidate = await f.service.renderCandidate({
      ...image,
      recipe: { ...neutral, shadows: 50 },
      reason: "Lift shadows",
    });
    const files = async () =>
      Promise.all(
        ["selected-recipe.json", "result.json", "review.html"].map((name) =>
          readFile(join(directory, name), "utf8"),
        ),
      );
    const before = await files();
    const ctl = new AbortController();
    if (stage === "save_started") {
      const log = f.service.log.bind(f.service);
      f.service.log = async (record, event) => {
        await log(record, event);
        if (event.type === "save_started") ctl.abort(new Error("Cancelled"));
      };
    } else {
      f.editors[0].save = async (_preview, signal) => {
        ctl.abort(new Error("Cancelled"));
        signal.throwIfAborted();
      };
    }
    await assert.rejects(
      f.service.saveCandidate(
        {
          ...image,
          preview_id: candidate.preview.id,
          summary: "Try candidate",
        },
        ctl.signal,
      ),
      /Cancelled/,
    );
    assert.equal(f.saves.length, 1);
    const inspected = await f.service.inspectImage(image);
    assert.equal(inspected.info.selected_preview_id, "000-baseline");
    assert.equal(inspected.info.last_save_confirmed, true);
    assert.deepEqual(inspected.info.last_confirmed_saved_recipe, neutral);
    assert.deepEqual(await files(), before);
    assert.equal(
      (await readdir(directory)).some((file) => file.endsWith(".tmp")),
      false,
    );
  });

test("cancellation after dispatch still records a confirmed selection", async (t) => {
  const f = await fixture(t);
  const ctl = new AbortController();
  const save = f.editors[0].save;
  f.editors[0].save = async (preview) => {
    const receipt = await save(preview);
    ctl.abort(new Error("Cancelled after dispatch"));
    return receipt;
  };
  const candidate = await f.service.renderCandidate({
    image_id: f.imageId,
    recipe: { ...neutral, shadows: 50 },
    reason: "Lift shadows",
  });
  const { info } = await f.service.saveCandidate(
    { image_id: f.imageId, preview_id: candidate.preview.id, summary: "Save" },
    ctl.signal,
  );
  assert.equal(f.saves.length, 1);
  assert.equal(info.last_save_confirmed, true);
  assert.equal(info.selected_preview_id, candidate.preview.id);
  const selected = join(info.artifacts_directory, "selected-recipe.json");
  assert.deepEqual(
    JSON.parse(await readFile(selected)),
    candidate.preview.recipe,
  );
});

for (const failure of ["PNG", "report", "selection"])
  test(
    "a missing " + failure + " cannot mask a confirmed MCP write",
    async (t) => {
      const f = await fixture(t);
      const { directory, previews } = f.service.current.record;
      if (failure === "PNG") await rm(previews[0].path);
      else if (failure === "selection")
        await mkdir(join(directory, "selected-recipe.json"));
      else {
        await rename(
          join(directory, "result.json"),
          join(directory, "initial.json"),
        );
        await mkdir(join(directory, "result.json"));
      }
      const response = await f.call("save_candidate", {
        image_id: f.imageId,
        preview_id: "000-baseline",
        summary: "Save",
      });
      assert.equal(response.isError, undefined);
      assert.equal(response.structuredContent.last_save_confirmed, true);
      assert.ok(response.structuredContent.warnings.length);
      assert.equal(f.saves.length, 1);
      if (failure === "PNG") assert.equal(response.content.length, 1);
      assert.equal(
        (await readdir(directory)).some((file) => file.endsWith(".tmp")),
        false,
      );
    },
  );
