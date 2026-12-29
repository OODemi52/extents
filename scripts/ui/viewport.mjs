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
      if (cmd === "load_image") {
        state.source = { ...args, requestId: result };
        state.textures = [];
      }
      if (cmd === "swap_requested_texture" || cmd === "start_full_image_load")
        state.textures?.push([cmd, args.requestId]);
      if (state.busy && cmd === "start_full_image_load") {
        await new Promise((resolve) => {
          state.finishLoad = resolve;
        });
      }
      if (cmd === "suspend_renderer_presentation") state.suspended = true;
      if (
        cmd === "set_frame_opening" ||
        cmd === "update_transform" ||
        cmd === "resume_renderer_presentation" ||
        cmd === "update_viewport"
      )
        log.push({ cmd, ...args });
      if (cmd === "resume_renderer_presentation") {
        if (state.busy) return false;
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
    assert.equal(last.manual, scale !== 0.97);
    const frame = await page.locator(".next-main").boundingBox();

    assert.deepEqual(resume.frame.surface, Object.values(page.viewportSize()));
    assert.deepEqual(resume.frame.opening.rect, [
      frame.x,
      frame.y,
      frame.x + frame.width,
      frame.y + frame.height,
    ]);
    assert.ok(frame.height > rect.height, "the opening includes the filmstrip");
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
  await ready("A.png");
  await resize(1280);
  await page.evaluate(() =>
    window.ui.transform.getState().setTransform({
      scale: 3,
      offsetX: 0.25,
      offsetY: -0.3,
    }),
  );
  await frames();
  await preview.evaluate((element) => {
    const before = element.getBoundingClientRect().width;
    // Select B in the same delivery as A's panel reflow, before the next
    // animation frame. The selection receipt can beat that scheduled frame.
    const observer = new ResizeObserver(() => {
      if (element.getBoundingClientRect().width === before) return;
      observer.disconnect();
      window.viewport.busy = true;
      window.ui.select(1);
    });
    observer.observe(element);
    document.querySelector('button[aria-label="Adjustments"]').click();
  });
  await page.waitForFunction(
    () =>
      window.viewport.finishLoad &&
      window.viewport.textures.some(
        ([cmd]) => cmd === "swap_requested_texture",
      ),
  );
  await page.evaluate(() => window.viewport.finishLoad());
  await ready("B.png");
  await page.waitForFunction(
    () =>
      window.viewport.log.filter(
        (v) => v.cmd === "resume_renderer_presentation" && v.path === "B.png",
      ).length >= 8,
  );
  const { source, textures, log } = await page.evaluate(() => window.viewport);
  assert.equal(source.fitScale, 0.97);
  const firstB = log.find((v) => v.path === "B.png");
  assert.equal(firstB.manual, false);
  assert.equal(source.viewportWidth, 944);
  assert.equal(firstB.width, source.viewportWidth);
  assert.deepEqual(source.frame, firstB.frame);
  for (const kind of ["swap_requested_texture", "start_full_image_load"]) {
    assert.ok(
      textures.some(([cmd, id]) => cmd === kind && id === source.requestId),
    );
  }
  await page.evaluate(() => (window.viewport.busy = false));
  await frames();
  await verify(0.97);
  console.log(
    "PASS a selection reserves Fit before its first busy resume and both textures",
  );
  await button("Adjustments").click();
  await frames();
  await page.evaluate(() => window.ui.transform.getState().setMode("manual"));
  await frames();
  const lastTransform = () =>
    page.evaluate(() => window.viewport.log.findLast((e) => e.scale != null));
  assert.equal((await lastTransform()).manual, true);
  await preview.press("Control+0");
  await frames();
  assert.equal((await lastTransform()).manual, false);
  await page.evaluate(() => (window.viewport.busy = true));
  await resize(1190);
  await resize(1220);
  await page.evaluate(() => {
    window.viewport.busy = false;
    window.viewport.log.length = 0;
  });
  await frames();
  await verify(0.97);
  assert.equal(await page.evaluate(() => window.viewport.log.length), 1);
  await resize(1280);
  console.log("PASS equal-scale Fit and latest layout survive a busy renderer");

  const materials = await page.evaluate(async () => {
    const start = window.viewport.log.length;
    for (const name of ["solid", "frost"]) {
      window.ui.settings.getState().setFrameMaterial(name);
      await new Promise(requestAnimationFrame);
      await new Promise(requestAnimationFrame);
    }
    return window.viewport.log.slice(start);
  });
  assert.deepEqual(
    materials.map((r) => [r.cmd, !!r.frame.opening]),
    [
      ["resume_renderer_presentation", false],
      ["resume_renderer_presentation", true],
    ],
  );
  const rail = await page.evaluate(async () => {
    const targets = ["Adjustments", "Photo information"].map((name) =>
      document.querySelector(`button[aria-label="${name}"]`),
    );
    const misses = [];
    const sample = () => {
      for (const [index, button] of targets.entries()) {
        const hit = document.elementFromPoint(
          innerWidth - 32,
          index ? innerHeight - 22 : 28,
        );

        if (!button.contains(hit)) misses.push(button.ariaLabel);
      }
    };
    const log = window.viewport.log;
    const start = log.length;

    sample();
    for (const index of [0, 1, 1, 0]) {
      targets[index].click();
      const end = performance.now() + 350;

      do {
        await new Promise(requestAnimationFrame);
        sample();
      } while (performance.now() < end);
    }

    return { misses, calls: log.slice(start) };
  });
  assert.deepEqual(rail.misses, []);
  assert.ok(!rail.calls.some((call) => call.cmd === "set_frame_opening"));
  const framesSent = rail.calls.filter(
    (call) => call.cmd === "resume_renderer_presentation",
  );
  assert.ok(new Set(framesSent.map((call) => call.width)).size >= 2);
  for (const { x, y, width, frame } of framesSent)
    assert.deepEqual(
      frame.opening.rect.slice(0, 3),
      [x, y, x + width].map(Math.round),
    );
  console.log("PASS fixed photo tools and one frame per panel layout");

  await queueResize();
  await preview.press("Control+0");
  await page.evaluate(() =>
    window.ui.settings.getState().setFrameMaterial("solid"),
  );
  await frames();
  await page.evaluate(() =>
    window.ui.settings.getState().setFrameMaterial("frost"),
  );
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
