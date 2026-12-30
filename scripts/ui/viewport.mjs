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
      if (cmd === "pick_white_balance") {
        state.pick = args;
        return { mode: "custom", kelvin: 6180, tint: 4 };
      }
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
      if (
        state.delayTextures &&
        (cmd === "swap_requested_texture" || cmd === "start_full_image_load")
      ) {
        await new Promise((resolve) => {
          state.delayTextures[cmd] = resolve;
        });
      }
      if (cmd === "swap_requested_texture") return [960, 640];
      if (cmd === "start_full_image_load")
        return { dimensions: [1280, 800], profileFallback: false };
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
    assert.equal(last.manualSize !== null, scale !== 0.97);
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
  assert.equal(firstB.manualSize, null);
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
  assert.deepEqual((await lastTransform()).manualSize, [700, 588]);
  await preview.press("Control+0");
  await frames();
  assert.equal((await lastTransform()).manualSize, null);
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

  const near = (value, expected) =>
    assert.ok(
      Math.abs(value - expected) < 1e-7,
      JSON.stringify({ value, expected }),
    );
  const drag = async (dx, dy = 0) => {
    await page.mouse.move(302, 295);
    await page.mouse.down();
    await page.mouse.move(302 + dx, 295 + dy, { steps: 3 });
  };
  await resize(1280);
  await preview.press("Space");
  await drag(640);
  await page.mouse.up();
  await drag(640);
  await frames();
  near((await lastTransform()).offsetX, 2);
  // Reverse by less than the click threshold without releasing the pointer.
  await page.mouse.move(940, 295);
  await frames();
  near((await lastTransform()).offsetX, 2 - (2 * 1.5) / 700);
  await page.mouse.up();
  console.log(
    "PASS the first reverse drag responds immediately at the photo edge",
  );

  await preview.press("Control+0");
  for (let i = 0; i < 4; i++) await preview.press("Control+=");
  await drag(96, -14);
  await page.mouse.up();
  await frames();
  const initial = await lastTransform();
  const width = 700 * 0.97 * 1.1 ** 4;
  near(initial.scale * 700, width);
  near(initial.offsetX * 700, 144);
  const wide = async () => {
    await button("Adjustments").click();
    await page.setViewportSize({ width: 1440, height: 600 });
    await frames();
    const rect = await preview.boundingBox();
    assert.deepEqual([rect.width, rect.height], [1104, 388]);
  };
  const narrow = async () => {
    await resize(1280);
    await button("Adjustments").click();
    await frames();
  };
  await wide();
  const projected = await page.evaluate(() =>
    window.ui.transform.getState().readVisible(),
  );
  near(projected.offsetX, 0);
  near(projected.offsetY * 388, 14 * 1.5);
  near(projected.scale * 388 * 1.6, width);
  await narrow();
  const restored = await lastTransform();
  for (const key of ["manualSize", "scale", "offsetX", "offsetY"])
    assert.deepEqual(restored[key], initial[key]);

  await wide();
  await preview.dispatchEvent("wheel", {
    deltaX: -13,
    deltaY: 12,
    bubbles: true,
    cancelable: true,
  });
  await frames();
  const wheeled = await lastTransform();
  assert.deepEqual(wheeled.manualSize, [1104, 388]);
  near(wheeled.scale * 388 * 1.6, width);
  near(wheeled.offsetX, 0);
  near(wheeled.offsetY * 388, (14 + 12) * 1.5);
  await narrow();
  near((await lastTransform()).offsetX, 0);
  await drag(-8);
  await page.mouse.up();
  await frames();
  const moved = await lastTransform();
  near(moved.offsetX * 700, -12);
  near(moved.scale * 700, width);
  console.log(
    "PASS resize alone restores pan, a wheel on a fitting axis starts from center",
  );

  await page.evaluate(() => {
    window.viewport.delayTextures = {};
    window.ui.select(2);
  });
  await page.waitForFunction(
    () => Object.keys(window.viewport.delayTextures).length === 2,
  );
  await preview.press("Control+-");
  await resize(1120);
  await page.evaluate(() =>
    window.viewport.delayTextures.swap_requested_texture(),
  );
  await frames();
  await resize(1250);
  await page.evaluate(() =>
    window.viewport.delayTextures.start_full_image_load(),
  );
  await ready("C.png");
  const loaded = await lastTransform();
  assert.deepEqual(loaded.manualSize, [700, 588]);
  near(loaded.scale, 0.97 * 0.9);
  await preview.press("Control+=");
  await frames();
  const zoomed = await lastTransform();
  assert.deepEqual(zoomed.manualSize, [670, 588]);
  near(zoomed.scale * 670, 0.97 * 0.9 * 700 * 1.1);
  console.log(
    "PASS delayed preview and full upload keep the manual zoom reference",
  );

  await preview.press("Control+0");
  await resize(1440);
  // A smaller opening can make the same magnification exceed 30 times
  // the new Fit. One zoom-out step should still remove exactly ten percent.
  await preview.evaluate((el) => {
    for (let i = 0; i < 40; i++)
      el.dispatchEvent(new WheelEvent("wheel", { ctrlKey: true, deltaY: -1 }));
  });
  await frames();
  near((await lastTransform()).scale, 30);
  await resize(940);
  await preview.dispatchEvent("wheel", { ctrlKey: true, deltaY: 1 });
  await frames();
  near((await lastTransform()).scale * 360, 30 * 860 * 0.9);
  console.log(
    "PASS zoom steps preserve magnification beyond a resized Fit limit",
  );

  await resize(1280);
  await preview.press("Control+0");
  await preview.press("Space");
  await frames();
  await preview.evaluate((element) => {
    const initial = element.clientWidth;
    const observer = new ResizeObserver(() => {
      if (element.clientWidth === initial) return;
      observer.disconnect();
      element.dispatchEvent(new WheelEvent("wheel", { deltaX: -24 }));
    });
    observer.observe(element);
  });
  await button("Adjustments").click();
  await frames();
  const firstPan = await lastTransform();
  assert.deepEqual(firstPan.manualSize, [944, 588]);
  near(firstPan.offsetX * 944, 36);
  near(firstPan.scale * 588 * 1.6, 3 * 700);
  console.log("PASS pan before the next panel draw uses the visible rectangle");

  await preview.press("Control+0");
  await frames();
  await preview.evaluate((element) => {
    window.viewport.delayTextures = null;
    window.viewport.log.length = 0;
    element.dispatchEvent(
      new WheelEvent("wheel", { ctrlKey: true, deltaY: -1 }),
    );
    window.ui.select(1);
  });
  await ready("B.png");
  await verify(0.97);
  assert.equal(
    await page.evaluate(() =>
      window.viewport.log.some((v) => v.path === "B.png" && v.manualSize),
    ),
    false,
  );
  console.log("PASS an uncommitted wheel gesture belongs only to its photo");

  // G and D invoke these layout actions in the native menu. Run the real
  // animation with a controlled 48 ms interruption, even on a slow machine.
  await button("Adjustments").click();
  await resize(1280);
  await preview.press("Space");
  await frames();
  await verify(3);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await frames();
  // Keep performance.now monotonic for the shell's existing panel animations.
  const [origin, elapsed] = await page.evaluate(() => [
    performance.timeOrigin,
    performance.now(),
  ]);
  await page.clock.install({ time: new Date(origin) });
  await page.clock.fastForward(Math.ceil(elapsed));
  const pause = async () =>
    page.clock.pauseAt(
      new Date((await page.evaluate(() => Date.now())) + 1000),
    );
  const step = async () => {
    await preview.press("Space");
    await page.clock.runFor(48);
    const scale = await page.evaluate(
      () => window.ui.transform.getState().readVisible().scale,
    );
    assert.ok(scale > 0.97 && scale < 3, "expected a live zoom frame");
  };
  const showGrid = async () => {
    await page.evaluate(() =>
      window.ui.layout.getState().setActiveLayout("grid"),
    );
    await grid.waitFor();
    await page.evaluate(() => (window.viewport.log.length = 0));
  };
  const waitForWidth = async (width) => {
    await page.waitForFunction(
      (value) =>
        window.viewport.log.findLast(
          (v) => v.cmd === "resume_renderer_presentation",
        )?.width === value,
      width,
    );
  };
  const firstResume = async () => {
    await waitForWidth(700);
    return page.evaluate(() =>
      window.viewport.log.find((v) => v.cmd === "resume_renderer_presentation"),
    );
  };
  const visibleWidth = async () => {
    const {
      scale,
      manualSize: [w, h],
    } = await page.evaluate(() => window.ui.transform.getState().readVisible());
    return Math.min(w, h * 1.6) * scale;
  };
  for (const scale of [0.97, 3]) {
    await pause();
    await step();
    await showGrid();
    await page.clock.runFor(240);
    await page.clock.resume();
    await button("Detail view").click();
    await ready("B.png");
    const first = await firstResume();
    assert.deepEqual(
      [first.path, first.width, first.height, first.scale],
      ["B.png", 700, 588, scale],
    );
    assert.deepEqual(first.manualSize, scale === 3 ? [700, 588] : null);
    const stored = await page.evaluate(() => {
      const { mode, scale, manualSize } = window.ui.transform.getState();
      return [mode, scale, manualSize ?? null];
    });
    assert.deepEqual(stored, [
      scale === 3 ? "manual" : "fit",
      scale,
      first.manualSize,
    ]);
    await verify(scale);
    await resize(1524);
    await waitForWidth(944);
    await verify(scale);
    near(await visibleWidth(), scale === 3 ? 2100 : 912.576);
    await resize(1280);
    await waitForWidth(700);
  }
  console.log(
    "PASS normal-motion Grid interruption restores the target in both directions",
  );

  await drag(48, 12);
  await page.mouse.up();
  await frames();
  const panned = await lastTransform();
  near(panned.offsetX * 700, 72);
  await showGrid();
  await button("Detail view").click();
  await ready("B.png");
  const returnedPan = await firstResume();
  for (const key of ["scale", "offsetX", "offsetY", "manualSize"])
    assert.deepEqual(returnedPan[key], panned[key]);
  console.log("PASS Grid preserves a deliberate pan at fixed zoom");

  await showGrid();
  // Deliver input on the first visible Detail layout, before its queued
  // presentation. Hold the receipt until after the next resize.
  await page.evaluate(() => {
    const el = document.querySelector('[aria-label="Photo preview"]');
    const observer = new ResizeObserver(() => {
      const rect = el.getBoundingClientRect();
      if (rect.width !== 700 || rect.height !== 588) return;
      observer.disconnect();
      window.viewport.beforeWheel = window.viewport.log.map((v) => v.cmd);
      window.viewport.hold = true;
      el.dispatchEvent(
        new WheelEvent("wheel", {
          ctrlKey: true,
          deltaY: -1,
          clientX: rect.x + 350,
          clientY: rect.y + 294,
        }),
      );
    });
    observer.observe(el);
    window.ui.layout.getState().setActiveLayout("detail");
  });
  await page.waitForFunction(
    () => window.viewport.release && window.viewport.beforeWheel,
  );
  assert.deepEqual(await page.evaluate(() => window.viewport.beforeWheel), []);
  const firstWheel = await firstResume();
  assert.deepEqual(firstWheel.manualSize, [700, 588]);
  near(firstWheel.scale, 3.3);
  near(firstWheel.offsetX, panned.offsetX * 1.1);
  await resize(1524);
  await release();
  await page.waitForFunction(() => window.ui.transform.getState().scale > 3);
  await waitForWidth(944);
  const wideWheel = await lastTransform();
  assert.deepEqual([wideWheel.width, wideWheel.height], [944, 588]);
  assert.deepEqual(wideWheel.manualSize, [700, 588]);
  near(wideWheel.scale * 700, 2310);
  near(await visibleWidth(), 2310);
  console.log(
    "PASS early wheel after Grid keeps its measured size across a delayed resume",
  );

  await resize(1280);
  await waitForWidth(700);
  await pause();
  await step();
  await step();
  await page.evaluate(() => {
    window.viewport.log.length = 0;
    window.ui.select(0);
  });
  await page.clock.runFor(250);
  await page.clock.resume();
  await ready("A.png");
  await verify(0.97);
  const selectedA = await firstResume();
  assert.deepEqual(
    [selectedA.path, selectedA.scale, selectedA.manualSize],
    ["A.png", 0.97, null],
  );
  console.log("PASS a reversed zoom cannot commit to a different photo");

  await pause();
  await step();
  await page.evaluate(() => {
    window.ui.select(1);
    window.ui.select(0);
  });
  await page.clock.runFor(240);
  await verify(0.97);
  console.log(
    "PASS a rapid A → B → A discards the old zoom even in one render",
  );

  const live = () =>
    page.evaluate(() => window.ui.transform.getState().readVisible());
  const holdPan = async () => {
    await preview.press("Space");
    await page.clock.runFor(240);
    await verify(3);
    // Align the next zoom with the simulated 16 ms frame boundary.
    const now = await page.evaluate(() => performance.now());
    await page.clock.runFor(16 - (Math.floor(now) % 16));
    await page.mouse.move(630, 350);
    await page.mouse.down();
    await page.mouse.move(658, 350);
    near((await live()).offsetX * 700, 42);
  };
  const heldFit = async () => {
    await holdPan();
    await step();
    await page.mouse.move(672, 350);
  };
  // The old pointer is still down on both sides of the 190 ms transition.
  for (const releaseMs of [176, 192, 224]) {
    await heldFit();
    await page.clock.runFor(releaseMs - 48);
    assert.equal((await live()).scale === 0.97, releaseMs >= 190);
    await page.mouse.up();
    await page.clock.runFor(300 - releaseMs);
    await page.clock.resume();
    await resize(1524);
    await waitForWidth(944);
    near(await visibleWidth(), 912.576);
    await verify(0.97);
    assert.equal(
      await page.evaluate(() => window.ui.transform.getState().mode),
      "fit",
    );
    await resize(1280);
    await waitForWidth(700);
    await pause();
  }
  console.log("PASS Fit supersedes a held pan released at 176, 192 or 224 ms");

  const resetFit = async () => {
    await preview.press("Control+0");
    await page.clock.runFor(240);
    await verify(0.97);
  };
  await heldFit();
  await page.mouse.up();
  const atPress = await live();
  await page.mouse.down();
  await page.mouse.move(640, 350);
  await page.mouse.up();
  await page.clock.runFor(240);
  const fresh = await lastTransform();
  near(fresh.scale, atPress.scale);
  near((fresh.offsetX - atPress.offsetX) * 700, -48);
  assert.deepEqual(fresh.manualSize, [700, 588]);
  console.log("PASS a fresh drag takes over from the visible Fit frame");

  await resetFit();
  await heldFit();
  const moving = await live();
  await preview.dispatchEvent("wheel", {
    ctrlKey: true,
    clientX: 630,
    clientY: 350,
    deltaY: -1,
  });
  await page.mouse.move(688, 350);
  await page.mouse.up();
  await page.clock.runFor(240);
  const wheel = await lastTransform();
  near(wheel.scale, moving.scale * 1.1);
  near(wheel.offsetX, moving.offsetX * 1.1);
  assert.deepEqual(wheel.manualSize, [700, 588]);
  console.log("PASS a wheel interrupts Fit without reviving the held pan");

  await resetFit();
  await holdPan();
  // A wheel can also take the pointer directly from a drag.
  await preview.dispatchEvent("wheel", { deltaX: 12 });
  await page.mouse.move(672, 350);
  await page.mouse.up();
  await page.clock.runFor(240);
  near((await lastTransform()).offsetX * 700, 42 - 18);
  console.log("PASS the old pointer cannot resume after wheel input");

  await resetFit();
  await heldFit();
  assert.equal(
    await page.evaluate(() =>
      document.body.classList.contains("cursor-grabbing"),
    ),
    false,
  );
  await button("Pick a neutral color").evaluate((el) => el.click());
  await page.clock.runFor(240);
  await page.mouse.up();
  assert.equal(await page.evaluate(() => window.viewport.pick), undefined);
  await page.keyboard.press("Escape");
  await page.clock.runFor(240);
  await verify(0.97);
  assert.equal(await page.evaluate(() => window.ui.state().owner), "A.png");
  console.log(
    "PASS arming the picker during a held Fit ignores the old release",
  );

  await preview.press("Space");
  await page.clock.runFor(240);
  await verify(3);
  await step();
  await button("Pick a neutral color").evaluate((el) => el.click());
  await page.clock.runFor(240);
  await page.clock.resume();
  await frames();
  await verify(0.97);
  assert.equal(
    await page.evaluate(() => window.ui.transform.getState().scale),
    0.97,
  );
  await preview.click({ position: { x: 350, y: 294 } });
  await page.waitForFunction(
    () =>
      window.ui.edits.getState().sidecar.recipe.white_balance?.kelvin === 6180,
  );
  assert.deepEqual(await page.evaluate(() => window.viewport.pick), {
    path: "A.png",
    x: 630,
    y: 350,
  });
  assert.equal(await page.evaluate(() => window.ui.state().owner), "A.png");
  console.log(
    "PASS arming the picker during Fit settles the target and picks the same photo",
  );
});
