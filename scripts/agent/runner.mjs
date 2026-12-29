import {
  appendFile,
  mkdir,
  mkdtemp,
  realpath,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import {
  CliEditor,
  RAW_HIGHLIGHT_NOTE,
  RECIPE_FIELDS,
  RECIPE_FIELD_DESCRIPTIONS,
  WHITE_BALANCE_PRESETS,
  validateRecipe,
} from "./cli-editor.mjs";
import { RetainedEditor } from "./retained-editor.mjs";
import { previewInfo, reviewPage, reportOutcome } from "./artifacts.mjs";

export const TOOLS = [
  {
    type: "function",
    name: "render_candidate",
    strict: true,
    description:
      "Render an absolute complete recipe for the one source image. It does not save edits. Inspect the returned preview before choosing it.",
    parameters: {
      type: "object",
      additionalProperties: false,
      required: ["recipe", "reason"],
      properties: {
        recipe: {
          type: "object",
          additionalProperties: false,
          required: [...RECIPE_FIELDS, "white_balance"],
          properties: {
            ...Object.fromEntries(
              RECIPE_FIELDS.map((key) => [
                key,
                {
                  type: "number",
                  description: RECIPE_FIELD_DESCRIPTIONS[key],
                  ...(key === "exposure_ev"
                    ? {}
                    : { minimum: -100, maximum: 100 }),
                },
              ]),
            ),
            white_balance: {
              description:
                "Copy the current absolute WB to retain it. Omission or null uses source-relative warmth and tint.",
              anyOf: [
                { type: "null" },
                {
                  type: "object",
                  additionalProperties: false,
                  properties: {
                    mode: { type: "string", enum: WHITE_BALANCE_PRESETS },
                  },
                  required: ["mode"],
                },
                {
                  type: "object",
                  additionalProperties: false,
                  properties: {
                    mode: { type: "string", enum: ["custom"] },
                    kelvin: { type: "number", minimum: 2000, maximum: 50000 },
                    tint: { type: "number", minimum: -150, maximum: 150 },
                  },
                  required: ["mode", "kelvin", "tint"],
                },
              ],
            },
          },
        },
        reason: {
          type: "string",
          description: "Brief description of the intended visible change.",
        },
      },
    },
  },
  {
    type: "function",
    name: "finish",
    strict: true,
    description:
      "Select an already-rendered preview, including the baseline, as the final result. The runner keeps the selection for review and handles any authorized save.",
    parameters: {
      type: "object",
      additionalProperties: false,
      required: ["preview_id", "summary"],
      properties: {
        preview_id: { type: "string" },
        summary: {
          type: "string",
          description:
            "Concise description of the result and any unmet request.",
        },
      },
    },
  },
];

export const INSTRUCTIONS = `You edit a photograph using Extents' deterministic tools.
Follow the user's photographic intent. You receive a baseline preview and its exact recipe.
Call one tool at a time. All recipe values are absolute, never accumulated deltas.
Keep unmodified settings unchanged. Render candidates, inspect their images, and select an
already-seen preview with finish. The unchanged baseline is a valid result.
Exposure is linear-light gain in EV. Contrast separates tones around a fixed gray pivot.
Shadows and highlights adjust dark and bright regions. Whites and blacks shape their endpoints.
Use white_balance for As Shot, Auto, a lighting preset, or custom Kelvin and tint.
With a null white_balance, temperature and tint are relative to the source. Saturation changes overall
color intensity. Vibrance targets muted colors. The nine signed controls range from -100 to
100 and are neutral at zero. Preview output is SDR sRGB.
${RAW_HIGHLIGHT_NOTE}
Report requests that require masks, local brushes, denoising, or generative tools.
Use brief visible-change descriptions, not a detailed reasoning transcript.`;

function textArgument(value, name, maxLength) {
  if (typeof value !== "string" || !value.trim() || value.length > maxLength) {
    throw new Error(
      `${name} must be a nonempty string of at most ${maxLength} characters`,
    );
  }
  return value;
}

function exactKeys(value, keys) {
  if (
    !value ||
    typeof value !== "object" ||
    Array.isArray(value) ||
    Object.keys(value).length !== keys.length ||
    keys.some((key) => !Object.hasOwn(value, key))
  ) {
    throw new Error(`Expected exactly: ${keys.join(", ")}`);
  }
}

/** Model-neutral loop. model.respond(event) returns exactly one named tool call. */
export async function runAgent(options, dependencies = {}) {
  const {
    source,
    instruction,
    cli,
    maxLongEdge = 1600,
    maxSteps = 6,
    prepareOnly = false,
    signal,
  } = options;
  const save = options.save === true && !prepareOnly;
  textArgument(instruction, "instruction", 16_000);
  if (!Number.isInteger(maxSteps) || maxSteps < 1 || maxSteps > 30)
    throw new Error("maxSteps must be between 1 and 30");
  if (!Number.isInteger(maxLongEdge) || maxLongEdge < 1 || maxLongEdge > 4096)
    throw new Error("maxLongEdge must be between 1 and 4096");
  if (!prepareOnly && !dependencies.model)
    throw new Error(
      "A model connection is required unless using --prepare-only",
    );
  let directory = options.directory
    ? resolve(options.directory)
    : await mkdtemp(join(tmpdir(), "extents-agent-"));
  if (options.directory)
    await mkdir(directory, { recursive: false, mode: 0o700 });
  directory = await realpath(directory);
  const editor = dependencies.createEditor
    ? dependencies.createEditor({
        source: resolve(source),
        directory,
        maxLongEdge,
        signal,
      })
    : new (options.oneShot ? CliEditor : RetainedEditor)({
        source: resolve(source),
        directory,
        cli,
        maxLongEdge,
        signal,
      });
  const result = {
    status: "running",
    directory,
    source: resolve(source),
    instruction,
    model: options.model ?? null,
    saved: false,
    previews: [],
    steps: 0,
  };
  const log = async (event) =>
    appendFile(
      join(directory, "events.jsonl"),
      JSON.stringify({ at: new Date().toISOString(), ...event }) + "\n",
    );
  await log({
    type: "started",
    source: result.source,
    instruction,
    model: result.model,
    maxSteps,
    maxLongEdge,
    save,
    prepareOnly,
  });
  let selected;
  try {
    signal?.throwIfAborted();
    await editor.initialize();
    const baseline = await editor.render({ id: "000-baseline" });
    result.previews.push(baseline);
    await log({ type: "preview", preview: previewInfo(baseline) });
    await writeFile(
      join(directory, "initial-recipe.json"),
      JSON.stringify(baseline.recipe, null, 2) + "\n",
      { flag: "wx" },
    );
    if (prepareOnly) {
      result.status = "prepared";
    } else {
      let event = {
        type: "start",
        instruction,
        instructions: save
          ? INSTRUCTIONS
          : INSTRUCTIONS +
            "\nThis run prepares a proposal for review. The photo's saved edits will stay unchanged.",
        tools: TOOLS,
        preview: baseline,
      };
      for (let step = 0; step < maxSteps; step++) {
        signal?.throwIfAborted();
        result.steps = step + 1;
        const response = await dependencies.model.respond(event, { signal });
        signal?.throwIfAborted();
        await log({
          type: "model_response",
          step: result.steps,
          calls: response.calls,
          text: response.text ?? "",
          usage: response.usage ?? null,
        });
        if (!Array.isArray(response.calls) || response.calls.length !== 1)
          throw new Error("Model must return exactly one tool call per step");
        const call = response.calls[0];
        textArgument(call.id, "tool call id", 256);
        let reply;
        let localError;
        try {
          const args =
            typeof call.arguments === "string"
              ? JSON.parse(call.arguments)
              : call.arguments;
          if (call.name === "render_candidate") {
            exactKeys(args, ["recipe", "reason"]);
            textArgument(args.reason, "reason", 2000);
            const recipe = validateRecipe(args.recipe);
            const id = String(step + 1).padStart(3, "0") + "-candidate";
            try {
              const preview = await editor.render({ id, recipe });
              result.previews.push(preview);
              reply = { ok: true, ...previewInfo(preview), preview };
            } catch (error) {
              if (signal?.aborted) throw error;
              // Native errors can include photo paths, filenames and stderr.
              // Keep them in the local log, outside the next model request.
              localError = error?.message ?? String(error);
              reply = {
                ok: false,
                error:
                  "Extents could not render this candidate. Try a different recipe or select an earlier preview.",
              };
            }
          } else if (call.name === "finish") {
            exactKeys(args, ["preview_id", "summary"]);
            textArgument(args.summary, "summary", 4000);
            selected = result.previews.find(
              (preview) => preview.id === args.preview_id,
            );
            if (!selected)
              throw new Error(
                "finish must select a preview rendered in this run",
              );
            result.summary = args.summary;
            result.selectedPreviewId = selected.id;
            break;
          } else {
            throw new Error(`Unknown tool: ${call.name}`);
          }
        } catch (error) {
          if (signal?.aborted) throw error;
          reply = { ok: false, error: error.message };
        }
        const { preview, ...loggedReply } = reply;
        await log({
          type: "tool_result",
          callId: call.id,
          result: loggedReply,
          localError,
        });
        event = {
          type: "tool_result",
          callId: call.id,
          reply: loggedReply,
          preview,
        };
      }
      if (selected) {
        signal?.throwIfAborted();
        await editor.assertSourceUnchanged();
        await writeFile(
          join(directory, "selected-recipe.json"),
          JSON.stringify(selected.recipe, null, 2) + "\n",
          { flag: "wx" },
        );
        if (save) {
          await log({ type: "save_started", selectedPreviewId: selected.id });
          signal?.throwIfAborted();
          result.save = await editor.save(selected, signal);
          if (result.save.warnings) result.warnings = [...result.save.warnings];
          result.saved = true;
        }
        result.status = "completed";
      } else {
        result.status = "limit_reached";
      }
    }
  } catch (error) {
    if (error.sidecarWriteAttempted) result.saved = null;
    result.status = signal?.aborted ? "cancelled" : "failed";
    result.error = error.message ?? String(error);
  } finally {
    try {
      await editor.close?.();
    } catch (error) {
      result.cleanupError = error.message ?? String(error);
    }
  }
  await reportOutcome(result, "Event log", () =>
    log({
      type: "finished",
      status: result.status,
      saved: result.saved,
      error: result.error ?? null,
      selectedPreviewId: result.selectedPreviewId ?? null,
    }),
  );
  await reportOutcome(result, "Result file", () =>
    writeFile(
      join(directory, "result.json"),
      JSON.stringify(result, null, 2) + "\n",
      { flag: "wx" },
    ),
  );
  await reportOutcome(result, "Review page", () =>
    reviewPage(directory, result),
  );
  return result;
}
