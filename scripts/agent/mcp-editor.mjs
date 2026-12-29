import { randomUUID } from "node:crypto";
import {
  appendFile,
  mkdir,
  mkdtemp,
  open,
  realpath,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { previewInfo, reviewPage, reportOutcome } from "./artifacts.mjs";
import { RAW_HIGHLIGHT_NOTE, validateRecipe } from "./cli-editor.mjs";
import { RetainedEditor } from "./retained-editor.mjs";

function text(value, name, limit) {
  if (typeof value !== "string" || !value.trim() || value.length > limit)
    throw new Error(
      `${name} must be a nonempty string of at most ${limit} characters`,
    );
  return value;
}

/** One loaded source per MCP connection. Handles prevent editing a replaced image. */
export class McpEditingService {
  static async create(options = {}, dependencies = {}) {
    const maxLongEdge = options.maxLongEdge ?? 1600;
    if (!Number.isInteger(maxLongEdge) || maxLongEdge < 1 || maxLongEdge > 4096)
      throw new Error("Preview long edge must be between 1 and 4096");
    let directory;
    if (options.directory) {
      directory = resolve(options.directory);
      await mkdir(directory, { mode: 0o700 });
    } else directory = await mkdtemp(join(tmpdir(), "extents-mcp-"));
    return new McpEditingService(
      { ...options, maxLongEdge, directory: await realpath(directory) },
      dependencies,
    );
  }

  constructor(options, dependencies) {
    this.options = options;
    this.createEditor =
      dependencies.createEditor ?? ((options) => new RetainedEditor(options));
    this.queue = Promise.resolve();
  }

  enqueue(operation, signal) {
    if (this.closing) return Promise.reject(new Error("MCP editor is closing"));
    const result = this.queue.then(() => {
      this.options.signal?.throwIfAborted();
      signal?.throwIfAborted();
      return operation();
    });
    this.queue = result.catch(() => {});
    return result;
  }

  async log(record, event) {
    await appendFile(
      join(record.directory, "events.jsonl"),
      JSON.stringify({ at: new Date().toISOString(), ...event }) + "\n",
    );
  }

  async artifacts(record) {
    await writeFile(
      join(record.directory, "result.json"),
      JSON.stringify(record, null, 2) + "\n",
    );
    await reviewPage(record.directory, record, { overwrite: true });
  }

  requireImage(imageId) {
    if (!this.current || this.current.record.imageId !== imageId)
      throw new Error(
        "Image handle is not loaded; use open_image and its returned image_id",
      );
    return this.current;
  }

  response(current, preview) {
    const { record } = current;
    return {
      preview,
      info: {
        image_id: record.imageId,
        source: record.source,
        preview: previewInfo(preview),
        initial_recipe: record.previews[0].recipe,
        last_confirmed_saved_recipe: record.lastSavedRecipe,
        selected_preview_id: record.selectedPreviewId ?? null,
        last_save_confirmed: record.saved,
        ...(record.warnings?.length ? { warnings: [...record.warnings] } : {}),
        candidates: record.previews.map((p) => ({
          preview_id: p.id,
          recipe: p.recipe,
        })),
        artifacts_directory: record.directory,
        limitations: `Tools edit global tone, white balance and color intensity. Masks, selective color grading and denoising are outside their scope. ${RAW_HIGHLIGHT_NOTE} Reopen after external sidecar changes. Keep the source inactive in the desktop while saving.`,
      },
    };
  }

  openImage({
    source,
    instruction = "MCP editing session",
    max_long_edge: maxLongEdge = this.options.maxLongEdge,
  }) {
    return this.enqueue(async () => {
      text(source, "source", 4096);
      text(instruction, "instruction", 16000);
      if (
        !Number.isInteger(maxLongEdge) ||
        maxLongEdge < 1 ||
        maxLongEdge > 4096
      )
        throw new Error("Preview long edge must be between 1 and 4096");
      await this.releaseCurrent();
      const imageId = randomUUID();
      const directory = join(this.options.directory, imageId);
      await mkdir(directory, { mode: 0o700 });
      const record = {
        imageId,
        directory,
        source: resolve(source),
        instruction,
        status: "running",
        saved: false,
        previews: [],
        steps: 0,
        transport: "MCP",
      };
      const editor = this.createEditor({
        source: record.source,
        directory,
        cli: this.options.cli,
        maxLongEdge,
        signal: this.options.signal,
      });
      const current = { editor, record };
      try {
        await editor.initialize();
        const preview = await editor.render({ id: "000-baseline" });
        record.previews.push(preview);
        record.lastSavedRecipe = preview.recipe;
        await writeFile(
          join(directory, "initial-recipe.json"),
          JSON.stringify(preview.recipe, null, 2) + "\n",
          { flag: "wx" },
        );
        await this.log(record, {
          type: "opened",
          source: record.source,
          instruction,
          baseline: previewInfo(preview),
        });
        await this.artifacts(record);
        this.current = current;
        return this.response(current, preview);
      } catch (error) {
        record.status = "failed";
        record.error = error.message;
        await editor.close?.();
        await this.artifacts(record);
        throw error;
      }
    });
  }

  inspectImage({ image_id: imageId }) {
    return this.enqueue(async () => {
      const current = this.requireImage(imageId);
      await current.editor.assertSourceUnchanged();
      const preview =
        current.record.previews.find(
          (p) => p.id === current.record.selectedPreviewId,
        ) ?? current.record.previews.at(-1);
      return this.response(current, preview);
    });
  }

  renderCandidate({ image_id: imageId, recipe, reason }) {
    return this.enqueue(async () => {
      const current = this.requireImage(imageId);
      text(reason, "reason", 2000);
      const canonical = validateRecipe(recipe);
      const { record, editor } = current;
      if (record.steps >= 30)
        throw new Error(
          "This image has reached the experimental limit of 30 candidate requests; reopen it to continue",
        );
      const id = String(++record.steps).padStart(3, "0") + "-candidate";
      await this.log(record, {
        type: "render_requested",
        recipe: canonical,
        reason,
        previewId: id,
      });
      try {
        const preview = await editor.render({ id, recipe: canonical });
        record.previews.push(preview);
        await this.log(record, {
          type: "rendered",
          preview: previewInfo(preview),
        });
        await this.artifacts(record);
        return this.response(current, preview);
      } catch (error) {
        await this.log(record, {
          type: "render_failed",
          previewId: id,
          error: error.message,
        });
        throw error;
      }
    });
  }

  saveCandidate({ image_id: imageId, preview_id: previewId, summary }, signal) {
    return this.enqueue(async () => {
      const current = this.requireImage(imageId);
      text(summary, "summary", 4000);
      const { record: previous, editor } = current;
      const preview = previous.previews.find((p) => p.id === previewId);
      if (!preview)
        throw new Error("Select a preview rendered for this image handle");
      await editor.assertSourceUnchanged();
      signal?.throwIfAborted();
      const persist = this.options.save !== false;
      // Stage both the recipe and the selection. The native adapter can still
      // cancel during preflight, before it has dispatched a sidecar write.
      const record = {
        ...previous,
        selectedPreviewId: preview.id,
        summary,
        saved: false,
      };
      delete record.save;
      delete record.error;
      delete record.warnings;
      const selected = join(record.directory, "selected-recipe.json");
      const staged = join(record.directory, `.selection-${randomUUID()}.tmp`);
      const file = await open(staged, "wx");
      let failure;
      try {
        try {
          await file.writeFile(JSON.stringify(preview.recipe, null, 2) + "\n");
        } finally {
          await file.close();
        }
        if (persist)
          await this.log(record, { type: "save_started", previewId });
        try {
          this.options.signal?.throwIfAborted();
          signal?.throwIfAborted();
          if (persist) {
            record.save = await editor.save(preview, signal);
            record.saved = true;
            record.lastSavedRecipe = preview.recipe;
            if (record.save.warnings)
              record.warnings = [...record.save.warnings];
          }
          record.status = "completed";
        } catch (error) {
          const cancelled = signal?.aborted || this.options.signal?.aborted;
          if (cancelled && !error.sidecarWriteAttempted) {
            await this.log(previous, {
              type: "save_cancelled",
              previewId,
              saved: false,
            }).catch(() => {});
            throw error;
          }
          if (error.sidecarWriteAttempted) record.saved = null;
          record.status = cancelled ? "cancelled" : "failed";
          record.error = error.message;
          failure = error;
        }
        // A cancellation after dispatch cannot invalidate a native receipt.
        await reportOutcome(record, "Selected recipe", () =>
          rename(staged, selected),
        );
        current.record = record;
      } finally {
        await rm(staged, { force: true }).catch(() => {});
      }
      await reportOutcome(record, "Event log", () =>
        this.log(record, {
          type: failure ? "save_failed" : "selected",
          previewId,
          saved: record.saved,
          ...(failure ? { error: record.error } : { summary }),
        }),
      );
      await reportOutcome(record, "Review files", () => this.artifacts(record));
      if (failure) throw failure;
      return this.response(current, preview);
    }, signal);
  }

  async releaseCurrent() {
    const current = this.current;
    if (!current) return;
    this.current = undefined;
    await current.editor.close?.();
    if (current.record.status === "running") current.record.status = "closed";
    await reportOutcome(current.record, "Closing log", () =>
      this.log(current.record, { type: "closed" }),
    );
    await reportOutcome(current.record, "Closing report", () =>
      this.artifacts(current.record),
    );
  }

  close() {
    if (!this.closing) {
      this.closing = this.queue.then(() => this.releaseCurrent());
      this.queue = this.closing.catch(() => {});
    }
    return this.closing;
  }
}
