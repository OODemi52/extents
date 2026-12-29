import { CliEditor } from "./cli-editor.mjs";
import { RenderWorker } from "./worker-client.mjs";

/** Same file/recipe rules as the one-shot adapter, with one retained GPU source. */
export class RetainedEditor extends CliEditor {
  async initialize() {
    await super.initialize();
    this.worker = new RenderWorker({
      cli: this.cli,
      source: this.source,
      signal: this.signal,
    });
    await this.worker.ready;
  }

  async renderReport({ path, recipe }) {
    return this.worker.render({
      output: path,
      recipe: recipe ?? null,
      settings: { size: { mode: "fit", maxLongEdge: this.maxLongEdge } },
    });
  }

  async close() {
    await this.worker?.close();
  }
}
