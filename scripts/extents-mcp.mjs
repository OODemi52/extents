#!/usr/bin/env node
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { z } from "zod";

import {
  RECIPE_FIELDS,
  RECIPE_FIELD_DESCRIPTIONS,
  WHITE_BALANCE_PRESETS,
} from "./agent/cli-editor.mjs";
import { McpEditingService } from "./agent/mcp-editor.mjs";

export const MAX_MCP_PNG_BYTES = 6 * 1024 * 1024;

const USAGE = `Usage: node scripts/extents-mcp.mjs [--cli <binary>] [--output-dir <new-dir>] [--max-long-edge <pixels>] [--no-save]

Local stdio MCP server: open_image, inspect_image, render_candidate, save_candidate.
Keeps one source loaded per connection. Opening another image releases the previous one.
Only save_candidate changes a sidecar. Run with --no-save for proposals only.
Use a trusted client. Replies include rendered previews, source paths and artifact paths.
Keep externally edited images inactive in the desktop; reselect them after saving.
No model/API key is needed: the connecting agent supplies the model.
Stdout is reserved for MCP messages. Artifacts and diagnostics go to stderr/files.
`;

export function parseMcpArguments(argv) {
  const options = {
    cli: fileURLToPath(
      new URL(
        `../src-tauri/target/debug/extents-cli${process.platform === "win32" ? ".exe" : ""}`,
        import.meta.url,
      ),
    ),
  };
  const seen = new Set();
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--help" || arg === "-h") return null;
    if (seen.has(arg)) throw new Error(`Duplicate option: ${arg}`);
    seen.add(arg);
    if (arg === "--no-save") {
      options.save = false;
      continue;
    }
    const key = {
      "--cli": "cli",
      "--output-dir": "directory",
      "--max-long-edge": "maxLongEdge",
    }[arg];
    if (!key) throw new Error(`Unknown option: ${arg}`);
    const value = argv[++i];
    if (!value || value.startsWith("--"))
      throw new Error(`Missing value for ${arg}`);
    options[key] = key === "maxLongEdge" ? Number(value) : value;
  }
  return options;
}

export function createMcpServer(service) {
  const server = new McpServer(
    { name: "extents", version: "0.1.0" },
    {
      instructions:
        "Open one photograph to inspect its baseline and saved recipe. Each candidate takes a complete absolute recipe. Copy all settings you want to retain. Inspect the returned images, then use save_candidate to preserve a rendered result. Opening another source replaces the image handle. The available controls adjust global tone, white balance and color intensity.",
    },
  );
  const imageId = z.string().min(1).describe("image_id returned by open_image");
  const recipe = z
    .object(
      Object.fromEntries(
        RECIPE_FIELDS.map((field) => [
          field,
          (field === "exposure_ev"
            ? z.number().finite()
            : z.number().min(-100).max(100)
          ).describe(RECIPE_FIELD_DESCRIPTIONS[field]),
        ]),
      ),
    )
    .extend({
      white_balance: z
        .union([
          z.object({ mode: z.enum(WHITE_BALANCE_PRESETS) }).strict(),
          z
            .object({
              mode: z.literal("custom"),
              kelvin: z.number().min(2000).max(50000),
              tint: z.number().min(-150).max(150),
            })
            .strict(),
        ])
        .nullable()
        .optional()
        .describe(
          "Copy the current white_balance to keep a preset or custom Kelvin and tint. Omission or null resets white balance to the source with relative warmth and tint.",
        ),
    })
    .strict();
  const reply = async (operation, saving = false) => {
    try {
      const { info, preview } = await operation();
      let image;
      try {
        const bytes = await readFile(preview.path);
        if (bytes.length > MAX_MCP_PNG_BYTES)
          throw new Error(
            "Preview exceeds the 6 MiB MCP image limit; reopen the source with a smaller max_long_edge",
          );
        image = {
          type: "image",
          data: bytes.toString("base64"),
          mimeType: "image/png",
        };
      } catch (error) {
        if (!saving || info.last_save_confirmed !== true) throw error;
        (info.warnings ??= []).push(
          "Saved successfully. Preview attachment unavailable: " +
            error.message,
        );
      }
      return {
        content: [
          { type: "text", text: JSON.stringify(info) },
          ...(image ? [image] : []),
        ],
        structuredContent: info,
      };
    } catch (error) {
      return {
        content: [{ type: "text", text: error.message ?? String(error) }],
        isError: true,
      };
    }
  };
  const reads = { readOnlyHint: true, openWorldHint: false };
  server.registerTool(
    "open_image",
    {
      description:
        "Open one source image, read its saved recipe (or defaults), and return a baseline preview plus metadata. Replaces the previously loaded source and returns a new image handle. Does not change image edits.",
      inputSchema: {
        source: z.string().min(1).max(4096),
        instruction: z.string().min(1).max(16000).optional(),
        max_long_edge: z.number().int().min(1).max(4096).optional(),
      },
      annotations: reads,
    },
    (args) => reply(() => service.openImage(args)),
  );
  server.registerTool(
    "inspect_image",
    {
      description:
        "Inspect the loaded source, baseline recipe, last confirmed saved recipe, candidate list, and selected or most recent preview. Reopen to load externally changed sidecars.",
      inputSchema: { image_id: imageId },
      annotations: reads,
    },
    (args) => reply(() => service.inspectImage(args)),
  );
  server.registerTool(
    "render_candidate",
    {
      description:
        "Render the ten numeric settings and optional white_balance on the retained source. Omission or null selects source-relative warmth and tint. Copy the current white_balance to keep it. Returns the applied recipe and PNG.",
      inputSchema: {
        image_id: imageId,
        recipe,
        reason: z.string().min(1).max(2000),
      },
      annotations: reads,
    },
    (args) => reply(() => service.renderCandidate(args)),
  );
  server.registerTool(
    "save_candidate",
    {
      description:
        "Select and preserve a preview already rendered for this image. Saves its exact recipe non-destructively through Extents' sidecar writer, unless this server was started with --no-save. Refuses a detected external sidecar conflict. The baseline is a valid choice.",
      inputSchema: {
        image_id: imageId,
        preview_id: z.string().min(1),
        summary: z.string().min(1).max(4000),
      },
      annotations: {
        readOnlyHint: false,
        destructiveHint: true,
        openWorldHint: false,
      },
    },
    (args, { signal }) =>
      reply(() => service.saveCandidate(args, signal), true),
  );
  return server;
}

async function main() {
  const options = parseMcpArguments(process.argv.slice(2));
  if (!options) {
    console.log(USAGE);
    return;
  }
  const controller = new AbortController();
  const service = await McpEditingService.create({
    ...options,
    signal: controller.signal,
  });
  const server = createMcpServer(service);
  let shutdown;
  const close = () => {
    if (!shutdown) {
      controller.abort(new Error("MCP connection closed"));
      shutdown = service.close().finally(() => server.close());
      shutdown.catch((error) => {
        console.error(`extents-mcp: ${error.message}`);
        process.exitCode = 1;
      });
    }
    return shutdown;
  };
  process.once("SIGINT", close);
  process.once("SIGTERM", close);
  process.stdin.once("end", close);
  server.server.onclose = close;
  await server.connect(new StdioServerTransport());
  console.error(`Extents MCP ready. Artifacts: ${service.options.directory}`);
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  main().catch((error) => {
    console.error(`extents-mcp: ${error.message}`);
    process.exitCode = 1;
  });
}
