import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const ready = (path) =>
    page.waitForFunction((path) => {
      const control = document.querySelector(
        '[aria-label="Edit exposure value"]',
      );
      return (
        window.ui.state().owner === path &&
        control &&
        !control.closest("[inert]")
      );
    }, path);
  await ready("A.png");
  await page.evaluate(() => {
    const bridge = window.__TAURI_INTERNALS__;
    const invoke = bridge.invoke.bind(bridge);
    const requests = [];
    const pending = new Map();
    const hold = new Map();
    window.renderer = { requests, pending, hold };
    bridge.invoke = async (cmd, args) => {
      if (cmd === "prepare_preview")
        return { path: args.path + ".jpg", width: 960, height: 640 };
      const result = await invoke(cmd, args);
      if (
        ![
          "load_image",
          "start_full_image_load",
          "get_source_white_balance",
          "get_display_scope",
          "resume_renderer_presentation",
          "update_transform",
          "swap_requested_texture",
        ].includes(cmd)
      )
        return result;
      requests.push({
        cmd,
        ...args,
        requestId: cmd === "load_image" ? result : args.requestId,
      });
      const key = cmd + ":" + args.path;
      const label = hold.get(key);
      if (label) {
        hold.delete(key);
        await new Promise((resolve, reject) =>
          pending.set(label, { resolve, reject }),
        );
      }
      if (cmd === "start_full_image_load")
        return { profileFallback: args.path === "B.png" };
      return result;
    };
  });

  const hold = (label, path, cmd = "start_full_image_load") =>
    page.evaluate(
      ([key, label]) => {
        window.renderer.hold.set(key, label);
      },
      [cmd + ":" + path, label],
    );
  const waiting = (label) =>
    page.waitForFunction((label) => window.renderer.pending.has(label), label);
  const release = (label, error) =>
    page.evaluate(
      ([label, error]) => {
        const task = window.renderer.pending.get(label);
        window.renderer.pending.delete(label);
        if (error) task.reject(new Error(error));
        else task.resolve();
      },
      [label, error],
    );
  const select = (index) => page.evaluate((i) => window.ui.select(i), index);
  const layout = (mode) =>
    page.evaluate(
      (mode) => window.ui.layout.getState().setActiveLayout(mode),
      mode,
    );
  const blocked = async () =>
    assert.ok(
      await page
        .getByLabel("Edit exposure value", { exact: true })
        .evaluate((e) => !!e.closest("[inert]")),
    );
  const alert = page.getByRole("alert");

  await hold("preview", "B.png");
  await select(1);
  await waiting("preview");
  await page
    .getByText("Preview · Loading full photo…", { exact: true })
    .waitFor();
  await blocked();
  const fullPhotoRequests = () =>
    page.evaluate(() =>
      window.renderer.requests
        .filter(
          (r) =>
            r.path === "B.png" &&
            ["get_source_white_balance", "get_display_scope"].includes(r.cmd),
        )
        .map((r) => r.cmd),
    );
  assert.deepEqual(await fullPhotoRequests(), []);
  await release("preview", "Unsupported photo");
  await alert.waitFor();
  assert.match(await alert.innerText(), /Unsupported photo/);
  assert.doesNotMatch(
    await alert.innerText(),
    /start_full_image_load|object Object/,
  );
  await blocked();
  await page.getByText("Photo unavailable", { exact: true }).waitFor();
  assert.deepEqual(await fullPhotoRequests(), []);
  await page.getByRole("button", { name: "Retry photo" }).click();
  await ready("B.png");
  assert.equal(await alert.count(), 0);
  console.log(
    "PASS preview and failed decode block edits, retry enables the developed photo",
  );

  await page.waitForFunction(() =>
    ["get_source_white_balance", "get_display_scope"].every((cmd) =>
      window.renderer.requests.some((r) => r.path === "B.png" && r.cmd === cmd),
    ),
  );
  console.log(
    "PASS white balance and scopes wait for a full photo and resume after retry",
  );

  const warning = page.getByText("sRGB fallback", { exact: false });
  await warning.waitFor();

  for (const error of [null, "late failure"]) {
    await hold("old", "A.png");
    await select(0);
    await waiting("old");
    assert.equal(await warning.count(), 0);
    await select(2);
    await ready("C.png");
    await hold("new", "A.png");
    await select(0);
    await waiting("new");
    await release("old", error);
    await page.evaluate(() => new Promise(requestAnimationFrame));
    await blocked();
    assert.equal(await alert.count(), 0);
    await release("new");
    await ready("A.png");
    await select(1);
    await ready("B.png");
    await warning.waitFor();
  }
  console.log("PASS ICC fallback belongs only to its selected full photo");
  console.log(
    "PASS older success and failure cannot finish a later request for the same path",
  );

  await hold("slow", "A.png", "load_image");
  await page.evaluate(() => window.ui.album.getState().setIsScrubbing(true));
  await select(0);
  await waiting("slow");
  await page.evaluate(() => window.ui.album.getState().setIsScrubbing(false));
  // Keep the selection receipt in flight past the normal 150ms full decode delay.
  await page.waitForTimeout(250);
  await release("slow");
  await ready("A.png");
  console.log(
    "PASS delayed request receipt after scrubbing still starts a full decode",
  );

  await layout("inspector");
  await hold("inspector", "B.png");
  await select(1);
  await waiting("inspector");
  await release("inspector");
  await page
    .locator('[data-detail-navigation="true"][aria-busy="false"]')
    .waitFor();
  const viewport = page.locator('[data-detail-navigation="true"]');
  await viewport.press("Control+=");
  await page.waitForFunction(() =>
    window.renderer.requests.some(
      (r) => r.cmd === "update_transform" && r.scale > 1,
    ),
  );
  await layout("grid");
  await select(0);
  await hold("detail", "A.png");
  await layout("detail");
  await waiting("detail");
  await blocked();
  await release("detail");
  await ready("A.png");
  const requests = await page.evaluate(() => window.renderer.requests);
  const last = (cmd) => requests.findLast((request) => request.cmd === cmd);
  const { path, requestId } = last("load_image");
  assert.equal(path, "A.png");
  assert.equal(
    last("resume_renderer_presentation").scale,
    requests.find((r) => r.cmd === "resume_renderer_presentation").scale,
  );
  for (const cmd of ["resume_renderer_presentation", "start_full_image_load"]) {
    assert.equal(last(cmd).path, path);
    assert.equal(last(cmd).requestId, requestId);
  }
  console.log(
    "PASS Detail A → Inspector B → Grid A → Detail presents the newly selected A",
  );

  await layout("inspector");
  await viewport.press("End");
  assert.ok(await page.evaluate(() => window.ui.album.getState().isScrubbing));
  await layout("detail");
  await ready("C.png");
  assert.equal(
    await page.evaluate(() => window.ui.album.getState().isScrubbing),
    false,
  );
  console.log(
    "PASS Inspector navigation settles after the originating view unmounts",
  );
});
