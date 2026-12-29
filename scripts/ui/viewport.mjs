import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const preview = page.getByRole("region", { name: "Photo preview" });
  const grid = page.getByRole("listbox", { name: "Photos", exact: true });
  const button = (name) => page.getByRole("button", { name, exact: true });
  await page.evaluate(() => {
    const bridge = window.__TAURI_INTERNALS__;
    const invoke = bridge.invoke.bind(bridge);
    const log = [];
    const state = (window.viewport = { log });
    bridge.invoke = async (cmd, args) => {
      if (cmd === "prepare_preview")
        return { path: args.path, width: 960, height: 640 };
      const result = await invoke(cmd, args);
      if (cmd === "load_image")
        state.source = { path: args.path, requestId: result };
      if (cmd === "suspend_renderer_presentation") state.suspended = true;
      if (
        cmd === "update_transform" ||
        cmd === "resume_renderer_presentation" ||
        cmd === "update_viewport"
      )
        log.push({ cmd, ...args });
      if (cmd === "resume_renderer_presentation") {
        state.suspended = false;
        // The native command has already run. Delay just its receipt.
        if (state.hold) {
          state.hold = false;
          await new Promise((resolve) => {
            state.release = resolve;
          });
        }
      }
      return result;
    };
  });
  const frames = () =>
    page.evaluate(
      () =>
        new Promise((done) =>
          requestAnimationFrame(() =>
            requestAnimationFrame(() => requestAnimationFrame(done)),
          ),
        ),
    );
  const resize = async (width) => {
    await page.setViewportSize({ width, height: 800 });
    await frames();
  };
  const ready = async (path) => {
    await page.waitForFunction(
      (path) =>
        window.ui.state().selected === path &&
        document.querySelector(
          '[data-detail-navigation="true"][aria-busy="false"]',
        ),
      path,
    );
    await frames();
  };
  const verify = async (scale) => {
    const { last, resume, bounds, source, suspended } = await page.evaluate(
      () => {
        const { source, log, suspended } = window.viewport;
        return {
          last: log.findLast((e) => e.scale != null),
          bounds: log.findLast((e) => e.width != null),
          resume: log.findLast((e) => e.cmd === "resume_renderer_presentation"),
          source,
          suspended,
        };
      },
    );
    const rect = await preview.boundingBox();
    assert.equal(suspended, false);
    assert.equal(resume.path, source.path);
    assert.equal(resume.requestId, source.requestId);
    for (const key of ["x", "y", "width", "height"])
      assert.equal(bounds[key], rect[key]);
    assert.deepEqual([last.scale, last.offsetX, last.offsetY], [scale, 0, 0]);
  };
  const release = async () => {
    await page.evaluate(() => {
      window.viewport.release();
      delete window.viewport.release;
    });
    await frames();
  };
  const queueResize = async () => {
    await resize(1280);
    await preview.press("Space");
    await frames();
    await verify(3);
    await page.evaluate(() => (window.viewport.hold = true));
    await resize(1200);
    await page.waitForFunction(() => !!window.viewport.release);
    await resize(1100);
  };
  await page.evaluate(() => window.ui.select(1));
  await ready("B.png");
  await queueResize();
  await preview.press("Control+0");
  await frames();
  await release();
  await verify(0.97);
  console.log("PASS Fit supersedes zoom while a resize receipt is pending");

  await preview.press("Space");
  await frames();
  await verify(3);
  for (let cycle = 0; cycle < 2; cycle++) {
    await button("Grid view").click();
    await grid.waitFor();
    await frames();
    await button("Detail view").click();
    await ready("B.png");
    await verify(3);
  }
  console.log("PASS returning from Grid retains manual zoom and center");

  await preview.press("Control+0");
  await frames();
  await queueResize();
  await button("Grid view").click();
  await grid.press("Home");
  await button("Detail view").click();
  await ready("A.png");
  await verify(0.97);
  await release();
  await verify(0.97);
  console.log(
    "PASS a new photo resumes before the old view replies and stays fitted",
  );
});
