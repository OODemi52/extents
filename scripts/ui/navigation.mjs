import assert from "node:assert/strict";
import { build } from "esbuild";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const button = (name) => page.getByRole("button", { name, exact: true });
  const state = () => page.evaluate(() => window.ui.state());
  const owner = (path) =>
    page.waitForFunction((p) => window.ui.state().owner === p, path);
  const selected = () =>
    page.evaluate(() => [...window.ui.album.getState().selectedPaths]);
  const edited = () =>
    page.evaluate(() =>
      window.ui.album
        .getState()
        .files.filter((f) => f.edited)
        .map((f) => f.path)
        .sort(),
    );
  const panelsHidden = () =>
    page.evaluate(() => window.ui.layout.getState().sidePanelsHidden);
  const search = page.getByLabel("Search photos");
  const preview = page.getByRole("region", { name: "Photo preview" });
  const filter = async (name) => {
    await button(/edit status/i).click();
    await page.getByRole("option", { name, exact: true }).click();
  };

  await page.keyboard.press("Tab");
  assert.ok(
    await page.evaluate(() => document.activeElement !== document.body),
  );
  assert.equal(
    await page.evaluate(
      () => getComputedStyle(document.activeElement).outlineWidth,
    ),
    "2px",
  );
  await button("Library").press("Tab");
  assert.equal(await panelsHidden(), false);
  assert.ok(
    await button("Open folder").evaluate((el) => el === document.activeElement),
  );

  await page.evaluate(async () => {
    localStorage.setItem(
      "extents-layout",
      JSON.stringify({
        version: 6,
        state: { activeEditTab: "ai", sidebarWidth: 250 },
      }),
    );
    await window.ui.layout.persist.rehydrate();
  });
  await button("Photo information").click();
  await button("Adjustments").click();
  await button("Edit exposure value").waitFor();
  const library = page.getByRole("separator", { name: "Resize library" });
  const strip = page.getByRole("separator", { name: "Resize filmstrip" });
  await library.press("ArrowRight");
  assert.equal(await library.getAttribute("aria-valuenow"), "266");
  const height = Number(await strip.getAttribute("aria-valuenow"));
  assert.equal(height, 112);
  await strip.press("ArrowDown");
  assert.equal(Number(await strip.getAttribute("aria-valuenow")), height - 16);
  assert.equal((await state()).selected, "A.png");

  await button("Select A.png").click();
  await page.keyboard.press("Tab");
  assert.equal(await panelsHidden(), true);
  await page.keyboard.press("Tab");
  assert.equal(await panelsHidden(), true);
  await button("Select A.png").click();
  await page.keyboard.press("Tab");
  assert.equal(await panelsHidden(), false);
  console.log(
    "PASS keyboard focus, divider keys, workspace Tab and legacy panel recovery",
  );

  await page.evaluate(() => window.ui.hold("save:A.png"));
  const temperature = page.getByRole("slider", {
    name: "Temperature",
    exact: true,
  });
  const before = await temperature.inputValue();
  await temperature.press("ArrowRight");
  assert.notEqual(await temperature.inputValue(), before);
  assert.equal((await state()).selected, "A.png");
  const saving = page.evaluate(() => window.ui.flush());
  await page.waitForFunction(() =>
    window.ui.state().busy.includes("save:A.png"),
  );
  assert.deepEqual(await edited(), []);
  await page.evaluate(() => window.ui.release("save:A.png", "fixture failure"));
  assert.equal(await saving, false);
  assert.deepEqual(await edited(), []);
  await button("Retry save").click();
  await page.waitForFunction(() => !window.ui.state().dirty);
  assert.deepEqual(await edited(), ["A.png"]);
  console.log(
    "PASS range keys adjust the selected photo and only a successful save marks it Edited",
  );

  await page.evaluate(() => {
    // A matched sibling can have neutral settings. Reorder the scan as well.
    window.ui.outside("C.png", 0);
    const album = window.ui.album.getState();
    album.setFiles(
      [...album.files]
        .reverse()
        .map((f) => (f.path === "C.png" ? { ...f, edited: true } : f)),
    );
  });
  assert.equal((await state()).selected, "A.png");
  await button("Show filters").click();
  await filter("Edited");
  await preview.press("ArrowRight");
  await owner("C.png");
  await preview.press("Meta+ArrowLeft");
  await owner("A.png");
  await search.fill("no-such-name");
  await owner(null);
  assert.deepEqual(await selected(), []);
  assert.equal(await button("Edit exposure value").count(), 0);
  await preview.press("ArrowRight");
  assert.equal((await state()).selected, undefined);
  await search.fill("");
  await owner("A.png");
  await filter("Unedited");
  await owner("B.png");
  await preview.press("ArrowRight");
  assert.equal((await state()).selected, "B.png");
  await filter("Any status");
  console.log(
    "PASS edited and unedited navigation, empty-result ownership and selection restoration",
  );

  await page.evaluate(() => {
    window.ui.hold("save:B.png");
    window.ui.edits.getState().setExposure(1);
    window.ui.edits.getState().setExposure(0);
  });
  const neutral = page.evaluate(() => window.ui.flush());
  await page.waitForFunction(() =>
    window.ui.state().busy.includes("save:B.png"),
  );
  await preview.press("ArrowLeft");
  assert.equal((await state()).selected, "A.png");
  await page.evaluate(() => window.ui.release("save:B.png"));
  assert.equal(await neutral, true);
  await owner("A.png");
  assert.deepEqual(await edited(), ["A.png", "B.png", "C.png"]);
  assert.equal((await state()).writes.at(-1).path, "B.png");
  console.log(
    "PASS a late neutral save updates its original owner after navigation",
  );

  await button("Grid view").click();
  const grid = page.getByRole("listbox", { name: "Photos", exact: true });
  await grid.getByRole("option", { name: "A.png" }).press("ArrowRight");
  await owner("B.png");
  assert.deepEqual(await selected(), ["B.png"]);
  await grid.getByRole("option", { name: "B.png" }).press("ArrowLeft");
  await owner("A.png");
  assert.deepEqual(await selected(), ["A.png"]);
  console.log("PASS focused grid options retain arrow-key navigation");
  const toggle = (name) =>
    grid.getByLabel("Select " + name).click({ modifiers: ["Meta"] });
  await toggle("B.png");
  await toggle("A.png");
  await owner("B.png");
  assert.deepEqual(await selected(), ["B.png"]);
  await toggle("C.png");
  await search.fill("C.png");
  await owner("C.png");
  assert.deepEqual(await selected(), ["C.png"]);
  await search.fill("");
  await page.evaluate(() => {
    const album = window.ui.album.getState();
    album.selectInverse(["A.png", "B.png", "C.png"]);
  });
  await owner("A.png");
  assert.deepEqual(await selected(), ["A.png", "B.png"]);
  await grid.press("Escape");
  await owner(null);
  await search.fill("B.png");
  assert.deepEqual(await selected(), []);
  await toggle("B.png");
  await owner("B.png");
  await grid.press("Enter");
  await preview.waitFor();
  assert.equal((await state()).selected, "B.png");
  console.log(
    "PASS grid toggle, inverse, hidden secondary selection, deliberate deselection and Enter",
  );

  const { outputFiles } = await build({
    entryPoints: ["scripts/ui/scanner.jsx"],
    bundle: true,
    write: false,
    define: { "process.env.NODE_ENV": '"production"' },
  });
  await page.evaluate(() => {
    const frame = document.createElement("iframe");

    frame.name = "scanner";
    document.body.append(frame);
  });
  const frame = page.frame({ name: "scanner" });

  await frame.addScriptTag({ content: outputFiles[0].text });
  await frame.waitForFunction(() => window.scan !== undefined);
  const targets = await frame.evaluate(async () => {
    const scan = window.scan;
    const selected = [];
    await scan.open("/One/C.png");
    scan.batch("/One/A.png");
    await scan.open("/One/B.png");
    scan.batch("/One/C.png");
    selected.push(scan.selected());
    scan.batch("/One/B.png");
    selected.push(scan.selected());
    await scan.open("/One/A.png");
    selected.push(scan.selected());
    scan.finish();
    await scan.open("/One/.hidden.png");
    scan.batch("/One/A.png");
    scan.finish();
    selected.push(scan.selected());
    await scan.openFolder("/One");
    await scan.open("/One/A.png");
    scan.batch("/One/B.png");
    scan.finish();
    selected.push(scan.selected());
    await scan.openFolder("/Two");
    scan.choose("/Three");
    scan.choose("/Two");
    scan.batch("/Two/D.png");
    scan.finish();
    await Promise.resolve();
    selected.push(scan.selected());
    await scan.openFolder("/Blocked");
    selected.push(scan.selected());
    scan.batch("/Blocked/partial.png");
    scan.fail();
    selected.push(scan.selected());
    return { selected, scans: scan.scans, warnings: scan.warnings };
  });
  assert.deepEqual(targets.selected, [
    null,
    "/One/B.png",
    "/One/A.png",
    null,
    null,
    "/Two/D.png",
    null,
    null,
  ]);
  assert.deepEqual(targets.scans, ["/One", "/One", "/One", "/Two", "/Blocked"]);
  assert.equal(targets.warnings.length, 2);
  assert.match(targets.warnings[0], /\.hidden\.png/);
  assert.match(targets.warnings[1], /A\.png/);
  console.log(
    "PASS latest explicit file, unavailable file, queued return and failed folder ownership",
  );
});
