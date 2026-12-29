import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

/** Private JSON-lines connection to a single image retained by extents-cli. */
export class RenderWorker {
  constructor({ cli, source, signal, timeoutMs = 120_000 }) {
    signal?.throwIfAborted();
    this.signal = signal;
    this.timeoutMs = timeoutMs;
    this.nextId = 0;
    this.stderr = "";
    this.child = spawn(cli, ["worker", source], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    this.ready = new Promise((resolve, reject) => {
      this.child.once("spawn", resolve);
      this.child.once("error", reject);
    });
    this.closed = new Promise((resolve) => {
      this.child.once("close", (code, signal) => {
        this.ended = true;
        this.signal?.removeEventListener("abort", this.onAbort);
        if (this.pending)
          this.fail(
            new Error(
              this.stderr.trim() || `Renderer exited (${code ?? signal})`,
            ),
          );
        resolve();
      });
    });
    this.child.on("error", (error) => this.fail(error));
    this.child.stdin.on("error", (error) => this.fail(error));
    this.child.stderr.on("data", (bytes) => {
      this.stderr = (this.stderr + bytes.toString()).slice(-4096);
    });
    this.lines = createInterface({
      input: this.child.stdout,
      crlfDelay: Infinity,
    });
    this.lines.on("line", (line) => {
      try {
        const response = JSON.parse(line);
        if (!this.pending || response.id !== this.pending.id)
          throw new Error("Renderer returned an unexpected response ID");
        if (typeof response.error === "string")
          this.settle(new Error(response.error));
        else if (response.result && typeof response.result === "object")
          this.settle(null, response.result);
        else throw new Error("Renderer returned an invalid response");
      } catch (error) {
        this.fail(error);
      }
    });
    this.onAbort = () =>
      this.fail(
        signal.reason instanceof Error
          ? signal.reason
          : new Error("Render cancelled"),
      );
    signal?.addEventListener("abort", this.onAbort, { once: true });
    if (signal?.aborted) this.onAbort();
  }

  settle(error, result) {
    const pending = this.pending;
    if (!pending) return;
    this.pending = undefined;
    clearTimeout(pending.timer);
    if (error) pending.reject(error);
    else pending.resolve(result);
  }

  fail(error) {
    this.failure ??= error;
    this.settle(error);
    if (!this.ended) this.child.kill();
  }

  async render(render) {
    await this.ready;
    this.signal?.throwIfAborted();
    if (this.failure) throw this.failure;
    if (this.ended || this.closing)
      throw new Error("Renderer is closed; reopen the image");
    if (this.pending)
      throw new Error("Wait for the current render before requesting another");
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => this.fail(new Error("Renderer request timed out")),
        this.timeoutMs,
      );
      this.pending = { id, resolve, reject, timer };
      this.child.stdin.write(JSON.stringify({ id, render }) + "\n", (error) => {
        if (error) this.fail(error);
      });
    });
  }

  async close() {
    if (this.ended) return;
    this.closing = true;
    if (this.pending) this.fail(new Error("Renderer closed during a request"));
    this.child.stdin.end();
    const terminate = setTimeout(() => this.child.kill(), 1000);
    const kill = setTimeout(() => this.child.kill("SIGKILL"), 3000);
    try {
      await this.closed;
    } finally {
      clearTimeout(terminate);
      clearTimeout(kill);
      this.lines.close();
      this.signal?.removeEventListener("abort", this.onAbort);
    }
  }
}
