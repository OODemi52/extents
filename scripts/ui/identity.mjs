import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const layout = (mode) =>
    page.evaluate(
      (mode) => window.ui.layout.getState().setActiveLayout(mode),
      mode,
    );
  const viewport = page.locator(
    "[data-detail-navigation=true][aria-busy=false]",
  );
  const ready = () => viewport.waitFor();
  await ready();
  await page.evaluate(() => {
    const bridge = window.__TAURI_INTERNALS__;
    const invoke = bridge.invoke.bind(bridge);
    const register = bridge.transformCallback.bind(bridge);
    const callbacks = new Map();
    const events = new Map();
    const pending = new Map();
    const calls = [];
    const scan = (window.scan = {
      number: 0,
      pending,
      calls,
      finish() {
        events.get("folder-scan-batch")({
          payload: [{ path: "A.png", fileName: "A.png" }],
        });
        events.get("folder-scan-complete")({});
      },
      release(key) {
        pending.get(key)();
        pending.delete(key);
      },
    });
    bridge.transformCallback = (callback, once) => {
      const id = register(callback, once);
      callbacks.set(id, callback);
      return id;
    };
    bridge.invoke = async (cmd, args) => {
      if (cmd === "plugin:dialog|open") return "/Photos";
      if (cmd === "plugin:event|listen" && args.event.startsWith("folder-")) {
        events.set(args.event, callbacks.get(args.handler));
        return args.handler;
      }
      if (cmd === "start_folder_scan") {
        scan.number++;
        return;
      }
      const n = scan.number;
      if (!n) return invoke(cmd, args);
      const wait = () =>
        new Promise((resolve) => pending.set(cmd + n, resolve));
      if (cmd === "load_sidecar") {
        const doc = await invoke(cmd, args);
        doc.revision = { source: "replacement-" + n, document: null };
        doc.recipe.exposure_ev = -n;
        return doc;
      }
      if (cmd === "get_thumbnail" || cmd === "prepare_preview") {
        calls.push({ n, cmd, path: args.path });
        if (n === 2) await wait();
        return cmd === "get_thumbnail"
          ? n + "-thumb.jpg"
          : { path: n + "-preview.jpg", width: 800, height: 600 };
      }
      const result = await invoke(cmd, args);
      if (
        [
          "load_image",
          "swap_requested_texture",
          "start_full_image_load",
          "resume_renderer_presentation",
        ].includes(cmd)
      )
        calls.push({
          n,
          cmd,
          ...args,
          requestId: cmd === "load_image" ? result : args.requestId,
        });
      if (cmd === "start_full_image_load") await wait();
      return result;
    };
  });

  const begin = async (n) => {
    await page.locator(".next-folder-picker").click();
    await page.waitForFunction((n) => window.scan.number === n, n);
  };
  const finish = async (n) => {
    await page.evaluate(() => window.scan.finish());
    await page.waitForFunction((n) => window.ui.state().ev === -n, n);
  };
  const waiting = (n) =>
    page.waitForFunction(
      (n) => window.scan.pending.has("start_full_image_load" + n),
      n,
    );
  const release = (key) =>
    page.evaluate((key) => window.scan.release(key), key);
  const blocked = () =>
    page
      .getByLabel("Edit exposure value", { exact: true })
      .evaluate((field) => !!field.closest("[inert]"));
  await page.evaluate(() => {
    window.ui.hold("save:A.png");
    window.ui.edits.getState().setExposure(1.25);
    void window.ui.flush();
  });
  await layout("grid");
  await page.locator(".next-folder-picker").click();
  await page.waitForFunction(() => window.ui.album.getState().isLoading);
  assert.equal(await page.evaluate(() => window.ui.state().dirty), true);
  assert.equal(await page.evaluate(() => window.scan.number), 0);
  await page.evaluate(() => window.ui.release("save:A.png"));
  await page.waitForFunction(() => window.scan.number === 1);
  await finish(1);
  await layout("detail");
  await waiting(1);
  assert.ok(await blocked());
  await release("start_full_image_load1");
  await ready();
  assert.equal(await blocked(), false);
  assert.deepEqual(await page.evaluate(() => window.ui.state().writes), [
    { path: "A.png", ev: 1.25, revision: null },
  ]);
  console.log(
    "PASS Grid rescan preserves the pending save and waits for the replacement photo",
  );

  // No rescan means the same image can move between views without another decode.
  await layout("inspector");
  await ready();
  await layout("grid");
  await begin(2);
  await finish(2);
  await layout("inspector");
  await waiting(2);
  await page.waitForFunction(() => window.scan.pending.size === 3);
  await layout("grid");
  await begin(3);
  await finish(3);
  await layout("detail");
  await waiting(3);
  for (const key of [
    "get_thumbnail2",
    "prepare_preview2",
    "start_full_image_load2",
  ])
    await release(key);
  await page.waitForFunction(() =>
    window.scan.calls.some(
      (c) => c.n === 3 && c.cmd === "swap_requested_texture",
    ),
  );
  assert.ok(await blocked());
  await release("start_full_image_load3");
  await ready();
  const calls = await page.evaluate(() => window.scan.calls);
  for (const n of [1, 2, 3]) {
    const commands = (cmd) => calls.filter((c) => c.n === n && c.cmd === cmd);
    const loads = commands("load_image");
    assert.equal(loads.length, 1);
    assert.equal(
      commands("start_full_image_load")[0].requestId,
      loads[0].requestId,
    );
    assert.ok(
      commands("get_thumbnail").length && commands("prepare_preview").length,
    );
    assert.ok(
      commands("swap_requested_texture").every((c) =>
        c.path.startsWith(n + "-"),
      ),
    );
  }
  assert.equal(await blocked(), false);
  console.log(
    "PASS same-path Inspector and Detail rescans reject previous thumbnails, previews and full replies",
  );
});
