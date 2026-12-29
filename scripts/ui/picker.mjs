import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const picker = page.getByRole("button", { name: "Pick a neutral color" });
  const preview = page.getByRole("region", { name: "Photo preview" });
  const error = page.getByText("Outside the image", { exact: false });

  await page.evaluate(() => {
    const bridge = window.__TAURI_INTERNALS__;
    const invoke = bridge.invoke.bind(bridge);
    const pending = new Map();
    let sequence = 0;
    window.picks = pending;

    bridge.invoke = (command, args) => {
      if (command !== "pick_white_balance") return invoke(command, args);
      return new Promise((resolve, reject) =>
        pending.set(++sequence, { resolve, reject }),
      );
    };
  });

  async function pick(number) {
    if ((await picker.getAttribute("aria-pressed")) !== "true")
      await picker.click();
    await preview.click({ position: { x: 155 + number * 12, y: 162 } });
    await page.waitForFunction((n) => window.picks.has(n), number);
  }

  async function reply(number, kelvin) {
    await page.evaluate(
      ([id, value]) => {
        const task = window.picks.get(id);
        window.picks.delete(id);
        if (value) task.resolve({ mode: "custom", kelvin: value, tint: 5 });
        else task.reject(new Error("Outside the image"));
      },
      [number, kelvin],
    );
    await page.evaluate(() => new Promise(requestAnimationFrame));
  }

  async function change(control, value) {
    await page.getByLabel(`Edit ${control} value`, { exact: true }).click();
    const field = page.getByLabel(`Set ${control}`, { exact: true });
    await field.fill(String(value));
    await field.press("Enter");
  }

  const recipe = () =>
    page.evaluate(() => window.ui.edits.getState().sidecar.recipe);

  await pick(1);
  await change("exposure", 1.25);
  await reply(1, 6100);
  assert.equal((await recipe()).white_balance.kelvin, 6100);
  assert.equal((await recipe()).exposure_ev, 1.25);
  await pick(2);
  await change("exposure", 2);
  assert.equal(await page.evaluate(() => window.ui.flush()), true);
  await reply(2);
  await error.waitFor();
  await pick(3);
  assert.equal(await error.count(), 0);
  await change("contrast", 20);
  await reply(3, 7100);
  assert.equal((await recipe()).white_balance.kelvin, 6100);
  console.log(
    "PASS exposure and save preserve a pending pick or error, contrast cancels it",
  );

  await pick(4);
  await pick(5);
  await reply(5, 4700);
  await reply(4);
  assert.equal((await recipe()).white_balance.kelvin, 4700);
  assert.equal(await error.count(), 0);
  await pick(6);
  await page.getByLabel("White balance preset").selectOption("cloudy");
  await reply(6, 6800);
  assert.equal((await recipe()).white_balance.mode, "cloudy");
  await pick(7);
  await page.evaluate(() => window.ui.select(1));
  await page.waitForFunction(() => window.ui.state().owner === "B.png");
  await reply(7, 8300);
  assert.equal((await recipe()).white_balance, undefined);
  console.log(
    "PASS a newer pick, preset and photo change reject earlier replies",
  );
});
