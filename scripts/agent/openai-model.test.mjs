import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { OpenAIModel } from "./openai-model.mjs";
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
const tinyPng = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jY1sAAAAASUVORK5CYII=",
  "base64",
);

test("OpenAI requests return tool-result images and continue private items without logging them", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "extents-openai-test-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const requests = [];
  const changed = {
    ...neutral,
    exposure_ev: -0.5,
    shadows: 25,
    tint: 15,
    vibrance: 35,
  };
  const privateItem = {
    id: "reasoning-fixture",
    type: "reasoning",
    summary: [],
    encrypted_content: "private-encrypted-fixture",
  };
  const responses = [
    {
      status: "completed",
      output: [
        privateItem,
        {
          type: "function_call",
          call_id: "call-render",
          name: "render_candidate",
          arguments: JSON.stringify({
            recipe: changed,
            reason: "Retain foreground detail while darkening.",
          }),
        },
      ],
    },
    {
      status: "completed",
      output: [
        {
          type: "function_call",
          call_id: "call-finish",
          name: "finish",
          arguments: JSON.stringify({
            preview_id: "001-candidate",
            summary: "Darker with retained shadows.",
          }),
        },
      ],
      usage: { total_tokens: 100 },
    },
  ];
  const model = new OpenAIModel({
    model: "fixture-vision-model",
    apiKey: "fixture-secret-key",
    async fetchImpl(url, request) {
      assert.equal(url, "https://api.openai.com/v1/responses");
      assert.equal(request.headers.Authorization, "Bearer fixture-secret-key");
      requests.push(JSON.parse(request.body));
      return { ok: true, json: async () => responses.shift() };
    },
  });
  const result = await runAgent(
    {
      source: join(root, "source.CR3"),
      directory: join(root, "run"),
      instruction: "Make it moodier",
      model: "fixture-vision-model",
      save: false,
    },
    {
      model,
      createEditor({ directory }) {
        return {
          async initialize() {},
          async assertSourceUnchanged() {},
          async render({ id, recipe = neutral }) {
            const path = join(directory, `${id}.png`);
            await writeFile(path, tinyPng);
            return {
              id,
              path,
              recipe,
              width: 1,
              height: 1,
              colorSpace: "sRGB",
              image: { sourceKind: "RAW", width: 6000, height: 4000 },
            };
          },
          async save() {
            assert.fail("no-save must not persist");
          },
        };
      },
    },
  );
  assert.equal(result.status, "completed");
  assert.equal(requests.length, 2);
  const first = requests[0];
  assert.equal(first.store, false);
  assert.equal(first.parallel_tool_calls, false);
  assert.equal(first.tool_choice, "required");
  const schema = first.tools.find((tool) => tool.name === "render_candidate")
    .parameters.properties.recipe;
  assert.deepEqual(new Set(schema.required), new Set([...Object.keys(neutral), "white_balance"]));
  assert.deepEqual(first.include, ["reasoning.encrypted_content"]);
  assert.equal(first.input[0].content[1].type, "input_image");
  assert.equal(
    first.input[0].content[1].image_url,
    `data:image/png;base64,${tinyPng.toString("base64")}`,
  );
  assert.doesNotMatch(
    first.input[0].content[0].text,
    /source.CR3|\/private\/|\/Users\//,
  );
  const continuation = requests[1].input;
  assert.deepEqual(continuation[1], privateItem);
  const output = continuation.at(-1);
  assert.equal(output.type, "function_call_output");
  assert.equal(output.call_id, "call-render");
  assert.deepEqual(JSON.parse(output.output[0].text).recipe, changed);
  assert.equal(output.output[1].type, "input_image");
  assert.equal(output.output[1].image_url, first.input[0].content[1].image_url);
  for (const name of await readdir(result.directory)) {
    if (name.endsWith(".png")) continue;
    assert.doesNotMatch(
      await readFile(join(result.directory, name), "utf8"),
      /fixture-secret-key|private-encrypted-fixture|data:image\/png;base64/,
    );
  }
});

test("candidate errors keep native paths and diagnostics in the local event log", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "extents-private-render-test-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const source = join(root, "private-session.CR3");
  const failure = `failed to parse sidecar ${source}.exts: local diagnostic`;
  const requests = [];
  const model = new OpenAIModel({
    model: "fixture",
    apiKey: "fixture",
    async fetchImpl(_url, request) {
      requests.push(JSON.parse(request.body));
      const first = requests.length === 1;
      const call = {
        type: "function_call",
        call_id: `call-${requests.length}`,
        name: first ? "render_candidate" : "finish",
        arguments: JSON.stringify(
          first
            ? { recipe: { ...neutral, shadows: 10 }, reason: "Lift shadows." }
            : { preview_id: "000-baseline", summary: "Keep baseline." },
        ),
      };
      return {
        ok: true,
        json: async () => ({ status: "completed", output: [call] }),
      };
    },
  });
  const result = await runAgent(
    {
      source,
      directory: join(root, "run"),
      instruction: "Lift shadows.",
      maxSteps: 2,
      save: false,
    },
    {
      model,
      createEditor({ directory }) {
        return {
          async initialize() {},
          async assertSourceUnchanged() {},
          async render({ id }) {
            if (id !== "000-baseline") throw new Error(failure);
            const path = join(directory, `${id}.png`);
            await writeFile(path, tinyPng);
            return { id, path, recipe: neutral, width: 1, height: 1 };
          },
        };
      },
    },
  );
  assert.equal(result.status, "completed");
  assert.equal(result.saved, false);
  assert.equal(requests.length, 2);
  assert.doesNotMatch(
    JSON.stringify(requests),
    /private-session|local diagnostic/,
  );
  const reply = JSON.parse(requests[1].input.at(-1).output[0].text);
  assert.equal(reply.ok, false);
  assert.match(reply.error, /render/i);
  const log = await readFile(join(result.directory, "events.jsonl"), "utf8");
  const events = log
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  assert.equal(
    events.find((e) => e.type === "tool_result").localError,
    failure,
  );
});

test("missing model and credentials are configuration errors before requesting the API", () => {
  assert.throws(
    () => new OpenAIModel({ model: "", apiKey: "fixture" }),
    /model supporting vision/,
  );
  assert.throws(
    () => new OpenAIModel({ model: "fixture", apiKey: "" }),
    /OPENAI_API_KEY/,
  );
});

test("failed and incomplete provider responses do not masquerade as a usable tool call", async () => {
  for (const [ok, body, pattern] of [
    [
      false,
      { error: { message: "Unsupported model" } },
      /request failed.*Unsupported model/,
    ],
    [true, { status: "incomplete", output: [] }, /incomplete/],
    [true, { status: "completed" }, /invalid|completed/],
  ]) {
    const model = new OpenAIModel({
      model: "fixture",
      apiKey: "fixture",
      fetchImpl: async () => ({ ok, status: 400, json: async () => body }),
    });
    await assert.rejects(
      model.respond({
        type: "tool_result",
        callId: "fixture",
        reply: { ok: false, error: "fixture" },
      }),
      pattern,
    );
  }
});
