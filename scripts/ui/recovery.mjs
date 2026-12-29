import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const photo = async (index, name) => {
    await page.evaluate((i) => window.ui.select(i), index);
    await page.waitForFunction(
      (path) => window.ui.state().owner === path,
      name,
    );
  };

  const replay = await page.evaluate(() => {
    const { edits, keepDraft, recoveredDraft } = window.ui;
    const source = edits.getState().sidecar;
    const path = source.source.path_hint;
    const balance = { mode: "custom", kelvin: 6200, tint: 8 };
    const draft = {
      ...source,
      recipe: { ...source.recipe, white_balance: balance },
    };
    const saved = {
      ...source,
      revision: { ...source.revision, document: "saved" },
      recipe: {
        white_balance: { tint: 8, kelvin: 6200, mode: "custom" },
        ...source.recipe,
      },
    };

    keepDraft(path, draft);
    const identical = recoveredDraft(path, saved);
    keepDraft(path, draft);
    saved.recipe.white_balance.tint = -6;
    const conflict = recoveredDraft(path, saved);
    saved.recipe.white_balance.tint = 8;
    recoveredDraft(path, saved);

    return {
      identical,
      recovered: conflict?.recipe.white_balance,
      revision: conflict?.revision.document,
    };
  });

  assert.equal(replay.identical, null);
  assert.equal(replay.recovered.tint, 8);
  assert.equal(replay.revision, null);
  console.log(
    "PASS saved white balance ignores key order, a different tint keeps the original draft and revision",
  );

  const rejected = await page.evaluate(() => {
    const { edits, keepDraft, recoveredDraft } = window.ui;
    const source = edits.getState().sidecar;
    const path = source.source.path_hint;
    const draft = { ...source.recipe, exposure_ev: 1.5 };
    const invalid = [
      {},
      [],
      { ...draft, whites: -101 },
      { ...draft, exposure_ev: "2" },
      { ...draft, exposure_ev: -500 },
      { ...draft, extra: 42 },
      { ...draft, white_balance: { mode: "shade", tint: 0 } },
      { ...draft, white_balance: { mode: "custom", kelvin: 900, tint: 0 } },
    ];
    const outcomes = invalid.map((recipe) => {
      keepDraft(path, { ...source, recipe });
      return recoveredDraft(path, source) === null;
    });
    keepDraft(path, { ...source, recipe: { ...draft, exposure_ev: 6 } });
    outcomes.push(recoveredDraft(path, source)?.recipe.exposure_ev === 6);
    keepDraft(path, source);
    recoveredDraft(path, source);
    return outcomes.every(Boolean);
  });
  assert.equal(rejected, true);
  console.log(
    "PASS damaged drafts stay out of the editor, valid CLI exposure survives recovery",
  );

  await page.evaluate(() => window.ui.previousExposure("B.png", 1.25));
  await photo(1, "B.png");
  const offer = page.getByRole("button", { name: /Import previous exposure/ });

  await offer.waitFor();
  assert.equal(await page.evaluate(() => window.ui.state().ev), 0);
  assert.equal(await page.evaluate(() => window.ui.state().writes.length), 0);
  await page.getByRole("button", { name: "Dismiss" }).click();
  await photo(0, "A.png");
  await photo(1, "B.png");
  await offer.click();
  await page.evaluate(() => window.ui.flush());
  const after = await page.evaluate(() => window.ui.state());

  assert.equal(after.disk["B.png"], 1.25);
  assert.equal(after.disk["A.png"], 0);
  assert.equal(after.writes.length, 1);
  await photo(0, "A.png");
  await photo(1, "B.png");
  await page.getByLabel("Edit exposure value", { exact: true }).waitFor();
  assert.equal(await offer.count(), 0);
  console.log(
    "PASS legacy exposure requires explicit import once, other photos stay untouched",
  );
});
