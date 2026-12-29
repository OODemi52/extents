import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const state = () => page.evaluate(() => window.ui.state());
  const owner = (path) =>
    page.waitForFunction((p) => window.ui.state().owner === p, path);
  const hold = (key) => page.evaluate((k) => window.ui.hold(k), key);
  const waiting = (key) =>
    page.waitForFunction((k) => window.ui.state().busy.includes(k), key);
  const release = (key, error) =>
    page.evaluate(([k, e]) => window.ui.release(k, e), [key, error]);
  const select = (i) => page.evaluate((i) => window.ui.select(i), i);
  const flush = () => page.evaluate(() => window.ui.flush());
  const edit = async (n) => {
    await page.getByLabel("Edit exposure value", { exact: true }).click();
    const field = page.getByLabel("Set exposure", { exact: true });
    await field.fill(String(n));
    await field.press("Enter");
    assert.equal((await state()).ev, n);
  };
  await hold("load:B.png");
  await page.keyboard.press("ArrowRight");
  await waiting("load:B.png");
  assert.equal((await state()).selected, "B.png");
  assert.ok(
    await page
      .getByLabel("Edit exposure value", { exact: true })
      .evaluate((e) => !!e.closest("[inert]")),
  );
  await page.keyboard.type("1");
  await page.keyboard.press("Enter");
  assert.equal((await state()).writes.length, 0);
  await release("load:B.png");
  await owner("B.png");
  assert.equal((await state()).ev, 0);
  console.log("PASS controls cannot edit A while B loads");
  for (const error of [null, "late failure"]) {
    await hold("load:A.png");
    await select(0);
    await waiting("load:A.png");
    await select(2);
    await owner("C.png");
    await release("load:A.png", error);
    assert.equal((await state()).owner, "C.png");
    assert.equal((await state()).loadError, null);
  }
  console.log("PASS obsolete load success and failure cannot replace C");
  await hold("save:C.png");
  await edit(1);
  const first = flush();
  await waiting("save:C.png");
  await edit(2);
  const second = flush();
  assert.equal((await state()).writes.length, 1);
  await release("save:C.png");
  assert.deepEqual(await Promise.all([first, second]), [true, true]);
  const after = await state();
  assert.deepEqual(
    after.writes.map((v) => v.ev),
    [1, 2],
  );
  assert.match(after.writes[1].revision, /^edit-/);
  assert.equal(after.dirty, false);
  assert.equal(after.disk["C.png"], 2);
  console.log(
    "PASS overlapping requests keep the newest edit and use its predecessor's receipt",
  );
  await hold("save:C.png");
  await edit(1.5);
  await select(0);
  await waiting("save:C.png");
  await release("save:C.png", "Disk full");
  await page.getByRole("alert").waitFor();
  assert.equal((await state()).ev, 1.5);
  assert.equal((await state()).dirty, true);
  assert.equal((await state()).disk["C.png"], 2);
  await page.getByText("Retry save", { exact: true }).click();
  await owner("A.png");
  assert.equal((await state()).disk["C.png"], 1.5);
  console.log(
    "PASS failed switch keeps a recoverable draft. Retry saves the right photo",
  );
  await edit(0.75);
  await page.evaluate(() => window.ui.outside("A.png", -2));
  assert.equal(await flush(), false);
  await page.getByRole("alert").waitFor();
  assert.equal((await state()).disk["A.png"], -2);
  await page.getByText("View recipe", { exact: true }).click();
  assert.equal(
    JSON.parse(await page.getByLabel("Unsaved recipe").inputValue())
      .exposure_ev,
    0.75,
  );
  await edit(1.5);
  assert.equal(
    JSON.parse(await page.getByLabel("Unsaved recipe").inputValue())
      .exposure_ev,
    1.5,
  );
  await page.getByText("Discard draft…").click();
  await page.getByText("Confirm discard").click();
  await page.waitForFunction(() => window.ui.state().ev === -2);
  assert.equal((await state()).dirty, false);
  console.log(
    "PASS external edit protected. Discard requires confirmation and reloads disk",
  );

  const close = () => page.evaluate(() => window.ui.requestClose());
  const takeCalls = () => page.evaluate(() => window.ui.windowCalls.splice(0));
  const draft = () =>
    page.evaluate(() =>
      JSON.parse(localStorage.getItem("extents.edit-draft.1:A.png")),
    );

  await close();
  assert.deepEqual(await takeCalls(), ["destroy"]);
  console.log("PASS clean close can destroy the main window");

  await hold("save:A.png");
  await edit(1);
  const closing = close();
  await waiting("save:A.png");
  assert.deepEqual(await takeCalls(), []);
  assert.equal((await draft()).recipe.exposure_ev, 1);
  await release("save:A.png", "Disk full");
  await closing;
  await page.getByRole("alert").waitFor();
  await close();
  assert.deepEqual(await takeCalls(), []);
  assert.equal((await state()).disk["A.png"], -2);
  assert.equal((await draft()).recipe.exposure_ev, 1);
  await page.getByRole("button", { name: "Retry save" }).click();
  await page.waitForFunction(() => !window.ui.state().dirty);
  assert.equal((await state()).disk["A.png"], 1);
  assert.equal(await draft(), null);
  console.log("PASS failed close keeps the draft until retry succeeds");

  await hold("save:A.png");
  await edit(2);
  const pendingClose = close();
  await waiting("save:A.png");
  await edit(3);
  assert.deepEqual(await takeCalls(), []);
  await release("save:A.png");
  await pendingClose;
  assert.equal((await state()).disk["A.png"], 3);
  assert.equal(await draft(), null);
  assert.deepEqual(await takeCalls(), ["close", "destroy"]);
  console.log(
    "PASS close waits for the newest edit before destroying the window",
  );
});
