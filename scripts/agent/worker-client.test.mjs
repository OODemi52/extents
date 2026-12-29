import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { RenderWorker } from "./worker-client.mjs";

async function fixture(t, source = "normal", options = {}) {
  const root = await mkdtemp(join(tmpdir(), "extents-worker-client-test-"));
  const cli = join(root, "fixture.mjs");
  await writeFile(
    cli,
    `#!/usr/bin/env node
import {createInterface} from 'node:readline';
const source=process.argv[3];
let count=0;
createInterface({input:process.stdin}).on('line',(line)=>{
  const request=JSON.parse(line);
  if(source==='hang')return;
  if(source==='exit'){process.exit(3);return;}
  if(source==='bad-id'){console.log(JSON.stringify({id:99,result:{}}));return;}
  if(source==='bad-json'){console.log('not JSON');return;}
  if(request.render.fail){console.log(JSON.stringify({id:request.id,error:'fixture request failed'}));return;}
  console.log(JSON.stringify({id:request.id,result:{pid:process.pid,index:++count}}));
});
`,
    { mode: 0o700 },
  );
  const worker = new RenderWorker({ cli, source, ...options });
  t.after(async () => {
    await worker.close();
    await rm(root, { recursive: true, force: true });
  });
  return worker;
}

test("successive requests reuse one process and recover from a tool-level failure", async (t) => {
  const worker = await fixture(t);
  const first = await worker.render({});
  await assert.rejects(worker.render({ fail: true }), /fixture request failed/);
  const second = await worker.render({});
  assert.equal(first.pid, second.pid);
  assert.equal(second.index, 2);
  await worker.close();
  assert.equal(worker.ended, true);
  await assert.rejects(worker.render({}), /closed/);
});

test("invalid response IDs and malformed stdout terminate the worker", async (t) => {
  for (const mode of ["bad-id", "bad-json"]) {
    const worker = await fixture(t, mode);
    await assert.rejects(worker.render({}));
    await worker.close();
    assert.equal(worker.ended, true);
    await assert.rejects(worker.render({}));
  }
});

test("a process exit rejects a waiting render instead of hanging", async (t) => {
  const worker = await fixture(t, "exit");
  await assert.rejects(worker.render({}), /exited/);
});

test("timeouts kill the worker and release the outstanding request", async (t) => {
  const worker = await fixture(t, "hang", { timeoutMs: 100 });
  await assert.rejects(worker.render({}), /timed out/);
  await worker.close();
  assert.equal(worker.ended, true);
});

test("cancellation stops an outstanding render and closes its process", async (t) => {
  const controller = new AbortController();
  const worker = await fixture(t, "hang", { signal: controller.signal });
  await worker.ready;
  const request = worker.render({});
  const rejection = assert.rejects(request, /fixture cancellation/);
  await new Promise((done) => setTimeout(done, 10));
  controller.abort(new Error("fixture cancellation"));
  await rejection;
  await worker.close();
  assert.equal(worker.ended, true);
});

test("overlapping worker requests fail clearly while the original remains bounded", async (t) => {
  const worker = await fixture(t, "hang", { timeoutMs: 100 });
  const first = worker.render({});
  const rejection = assert.rejects(first, /timed out/);
  await worker.ready;
  await assert.rejects(worker.render({}), /current render/);
  await rejection;
});

test("a missing executable is a startup error with a clean close", async () => {
  const worker = new RenderWorker({
    cli: "/not-an-extents-binary",
    source: "fixture",
  });
  await assert.rejects(worker.ready, /ENOENT/);
  await worker.close();
  assert.equal(worker.ended, true);
});
