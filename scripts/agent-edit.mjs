#!/usr/bin/env node
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { OpenAIModel } from "./agent/openai-model.mjs";
import { runAgent } from "./agent/runner.mjs";
import { RAW_HIGHLIGHT_NOTE } from "./agent/cli-editor.mjs";

const USAGE = `Usage: node scripts/agent-edit.mjs <image> --instruction "photographic goal" [options]

  --model <id>            Vision/tool-capable OpenAI model (or EXTENTS_AGENT_MODEL)
  --prepare-only          Render the saved baseline; no model request or sidecar write
  --save                  Write the selected recipe to the photo's sidecar
  --no-save               Keep the proposal in the run folder for review (default)
  --output-dir <new-dir>  New artifact directory (default: a private temporary directory)
  --max-steps <n>         Maximum model turns, 1..30 (default: 6)
  --max-long-edge <n>     Preview long edge, 1..4096 (default: 1600)
  --cli <executable>      Override the local extents-cli binary
  --one-shot              Reopen the source for each preview (comparison/fallback)

Review the proposed edit in review.html and selected-recipe.json in the run folder.
Only --save changes the sidecar. The original image is always preserved.
Keep the image inactive in the desktop while saving externally. Reselect it
afterward to load the sidecar.
OPENAI_API_KEY is read from the environment, never from command arguments.
The OpenAI adapter sends rendered previews and the instruction to the API.
${RAW_HIGHLIGHT_NOTE}
`;

export function parseArguments(argv) {
  const options = { save: false };
  const seen = new Set();
  const valueFlags = new Map([
    ["--instruction", "instruction"],
    ["--model", "model"],
    ["--output-dir", "directory"],
    ["--max-steps", "maxSteps"],
    ["--max-long-edge", "maxLongEdge"],
    ["--cli", "cli"],
  ]);
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--help" || arg === "-h") return null;
    if (arg.startsWith("-")) {
      if (seen.has(arg)) throw new Error(`Duplicate option: ${arg}`);
      seen.add(arg);
      if (arg === "--save" || arg === "--no-save") {
        if (seen.has("--save") && seen.has("--no-save"))
          throw new Error("Choose either --save or --no-save");
        options.save = arg === "--save";
      } else if (arg === "--prepare-only") options.prepareOnly = true;
      else if (arg === "--one-shot") options.oneShot = true;
      else {
        const key = valueFlags.get(arg);
        if (!key) throw new Error(`Unknown option: ${arg}`);
        const value = argv[++i];
        if (value === undefined || value.startsWith("--"))
          throw new Error(`Missing value for ${arg}`);
        options[key] = ["maxSteps", "maxLongEdge"].includes(key)
          ? Number(value)
          : value;
      }
    } else {
      if (options.source) throw new Error("Only one source image is supported");
      options.source = arg;
    }
  }
  if (!options.source || !options.instruction?.trim())
    throw new Error("Provide an image and --instruction; use --help for usage");
  options.model ??= process.env.EXTENTS_AGENT_MODEL;
  options.cli ??= fileURLToPath(
    new URL(
      `../src-tauri/target/debug/extents-cli${process.platform === "win32" ? ".exe" : ""}`,
      import.meta.url,
    ),
  );
  return options;
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  if (!options) {
    console.log(USAGE);
    return;
  }
  const controller = new AbortController();
  process.once("SIGINT", () =>
    controller.abort(new Error("Cancelled by user")),
  );
  const model = options.prepareOnly
    ? undefined
    : new OpenAIModel({ model: options.model });
  console.error(
    options.prepareOnly
      ? "Preparing baseline locally…"
      : "Starting Extents agent run…",
  );
  const result = await runAgent(
    { ...options, signal: controller.signal },
    { model },
  );
  console.log(JSON.stringify(result, null, 2));
  if (!["completed", "prepared"].includes(result.status))
    process.exitCode = result.status === "cancelled" ? 130 : 1;
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  main().catch((error) => {
    console.error(`extents-agent: ${error.message}`);
    process.exitCode = 1;
  });
}
