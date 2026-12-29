import assert from "node:assert/strict";
import { withEditor } from "./browser.mjs";

await withEditor(async (page) => {
  const button = (name) => page.getByRole("button", { name, exact: true });
  const grid = page.getByRole("listbox", { name: "Photos", exact: true });
  const strip = page.getByRole("listbox", { name: "Filmstrip", exact: true });
  const resize = async (width, height) => {
    await page.setViewportSize({ width, height });
    await frames();
  };
  // Wait for ResizeObserver, the queued viewport update, then layout.
  const frames = () =>
    page.evaluate(
      () =>
        new Promise((done) =>
          requestAnimationFrame(() =>
            requestAnimationFrame(() => requestAnimationFrame(done)),
          ),
        ),
    );
  const scrollAway = async (list, axis, limit) => {
    await list.evaluate((el, axis) => (el[axis] = 4000), axis);
    await frames();
    const result = await list.evaluate((el, axis) => {
      const active = document.getElementById(
        el.getAttribute("aria-activedescendant"),
      );
      return {
        scroll: el[axis],
        mounted: el.querySelectorAll('[role="option"]').length,
        path: active?.getAttribute("aria-label"),
        position: active?.getAttribute("aria-posinset"),
        total: active?.getAttribute("aria-setsize"),
      };
    }, axis);
    assert.equal(result.scroll, 4000);
    assert.ok(result.mounted < limit);
    assert.equal(result.path, "C.png");
    assert.equal(result.position, "512");
    assert.equal(result.total, "512");
  };
  const visible = async (list, path) => {
    await list
      .getByRole("option", { name: path, exact: true, selected: true })
      .waitFor();
    await frames();
    const bounds = await list.evaluate((el) => {
      const item = document.getElementById(
        el.getAttribute("aria-activedescendant"),
      );
      if (!item) return null;
      const box = el.getBoundingClientRect();
      const r = item.getBoundingClientRect();
      return {
        path: item.getAttribute("aria-label"),
        left: r.left - box.left,
        top: r.top - box.top,
        right: box.right - r.right,
        bottom: box.bottom - r.bottom,
      };
    });
    assert.equal(bounds?.path, path);
    assert.ok(
      Math.min(bounds.left, bounds.top, bounds.right, bounds.bottom) >= 0,
      JSON.stringify(bounds),
    );
    return bounds;
  };
  await page.evaluate(() => {
    // Keep the three existing sidecar fixtures at the edges and in the middle.
    const [first, middle, last] = window.ui.album.getState().files;
    function filler(prefix, length) {
      return Array.from({ length }, (_, i) => {
        const path = prefix + i + ".png";
        return { ...first, path, fileName: path };
      });
    }
    window.ui.album
      .getState()
      .setFiles([
        first,
        ...filler("A", 255),
        middle,
        ...filler("B", 254),
        last,
      ]);
  });
  await resize(1280, 800);
  await visible(strip, "A.png");
  await page.waitForFunction(() => window.ui.prefetches.length > 0);
  await strip.evaluate((el) => {
    window.ui.prefetches.length = 0;
    el.scrollLeft = el.scrollWidth / 2;
  });
  await page.waitForFunction(() => window.ui.prefetches.length > 0);
  const batch = await page.evaluate(() => window.ui.prefetches[0]);
  const mounted = await strip
    .getByRole("option")
    .evaluateAll((items) =>
      items.map((item) => item.getAttribute("aria-label")),
    );

  // The selected first photo stays mounted. Only warm the 30 neighbors
  // on either side of the new range, even after a long scroll.
  assert.equal(new Set(batch).size, 60);
  assert.ok(batch.every((path) => !mounted.includes(path)));
  console.log(
    "PASS filmstrip prefetch follows the visible range after a long scroll",
  );

  await button("Grid view").click();
  await grid.press("Home");
  await visible(grid, "A.png");
  // Resize from the real scroll event, before its queued React frame runs.
  // The scrollport loses 256 px (six columns to four) in the same turn.
  for (const input of ["End", "Home", "scroll"]) {
    await grid.evaluate((el) => {
      el.addEventListener(
        "scroll",
        () => {
          el.style.width = el.clientWidth - 256 + "px";
          window.dispatchEvent(new Event("resize"));
        },
        { once: true },
      );
    });
    if (input === "scroll") await grid.evaluate((el) => (el.scrollTop = 4000));
    else await grid.press(input);
    await frames();
    assert.equal(await grid.evaluate((el) => el.clientWidth), 688);
    if (input === "scroll") {
      // Item 162 is in row 27 at six columns and row 40 at four.
      assert.equal(await grid.evaluate((el) => el.scrollTop), 4000 + 13 * 148);
    } else await visible(grid, input === "End" ? "C.png" : "A.png");
    await grid.evaluate((el) => (el.style.width = ""));
    await frames();
  }
  console.log(
    "PASS End, Home and wheel scroll survive resize before scroll rAF",
  );
  await resize(1280, 600);
  await grid.evaluate((el) => (el.scrollTop = 4000));
  await frames();
  // Select the rendered item at index 186 in the sorted view, then leave it
  // below the fold. Growing the window must not turn it into the anchor.
  await grid.evaluate((el) => {
    const path = el.querySelector('[aria-posinset="187"]').ariaLabel;
    window.ui.select(
      window.ui.album.getState().files.findIndex((file) => file.path === path),
    );
  });
  await frames();
  await grid.evaluate((el) => (el.scrollTop = 4000));
  await frames();
  const rowOffset = (position) =>
    grid.evaluate((el, position) => {
      const item = el.querySelector(`[aria-posinset="${position}"]`);
      return item.getBoundingClientRect().top - el.getBoundingClientRect().top;
    }, position);
  assert.equal(await rowOffset(187), 598);
  const originalOffset = await rowOffset(163);
  await resize(1024, 930);
  assert.equal(await rowOffset(163), originalOffset);
  assert.equal(await grid.evaluate((el) => el.scrollTop), 5924);
  await resize(1280, 800);
  await grid.press("End");
  await visible(grid, "C.png");
  await resize(900, 600);
  await visible(grid, "C.png");
  await resize(1440, 930);
  await visible(grid, "C.png");
  // WebKit can clamp the bottom at an intermediate, taller size that
  // never reaches the resize listener before the drag reverses.
  await grid.evaluate((el) => {
    el.scrollTop = el.scrollHeight - el.clientHeight - 40;
    el.style.height = el.clientHeight - 2 + "px";
    window.dispatchEvent(new Event("resize"));
    el.style.width = el.clientWidth - 60 + "px";
    window.dispatchEvent(new Event("resize"));
  });
  await frames();
  await visible(grid, "C.png");
  await grid.evaluate((el) => {
    el.style.width = "";
    el.style.height = "";
  });
  await frames();
  // Freeze two successive column changes at their first frame. The second
  // animation must start from the old on-screen row, not the old scroll offset.
  // Pause in the resize task so a slow test runner cannot miss the animation.
  const freezeNextReflow = () =>
    grid.evaluate((el) => {
      window.addEventListener(
        "resize",
        () => {
          const option = document.getElementById(
            el.getAttribute("aria-activedescendant"),
          );
          const animation = option.parentElement.getAnimations()[0];
          animation.pause();
          animation.currentTime = 0;
        },
        { once: true },
      );
    });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await frames();
  for (const [width, height] of [
    [1280, 800],
    [1024, 600],
  ]) {
    await freezeNextReflow();
    await resize(width, height);
    const inside = await grid.evaluate((el) => {
      const option = document.getElementById(
        el.getAttribute("aria-activedescendant"),
      );
      const animation = option.parentElement.getAnimations()[0];

      if (animation?.playState !== "paused") return false;
      const item = option.getBoundingClientRect();
      const box = el.getBoundingClientRect();

      return (
        item.top >= box.top &&
        item.bottom <= box.bottom &&
        item.left >= box.left &&
        item.right <= box.right
      );
    });
    assert.ok(inside, "active row disappeared during reflow at " + width);
  }
  await grid.evaluate((el) =>
    el.getAnimations({ subtree: true }).forEach((a) => a.cancel()),
  );
  await page.emulateMedia({ reducedMotion: "reduce" });
  await frames();
  // With 498 photos End moves from the first column to the last. Narrow
  // again with six columns while the horizontal reflow is still active.
  await page.evaluate(() => {
    const { files, setFiles } = window.ui.album.getState();
    window.restoreFiles = () => setFiles(files);
    setFiles([...files.slice(0, 497), files.at(-1)]);
  });
  await resize(1440, 800);
  await grid.press("End");
  await visible(grid, "C.png");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await frames();
  await freezeNextReflow();
  await resize(1384, 800);
  await resize(1240, 800);
  await visible(grid, "C.png");
  await grid.evaluate((el) => {
    el.getAnimations({ subtree: true }).forEach((a) => a.cancel());
    window.restoreFiles();
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await resize(1440, 930);
  await grid.press("End");
  await visible(grid, "C.png");
  console.log("PASS interrupted grid reflow keeps the active row on screen");
  await scrollAway(grid, "scrollTop", 128);
  const anchor = await grid.evaluate((el) => {
    const bounds = el.getBoundingClientRect();
    return [...el.querySelectorAll('[role="option"]')]
      .find((item) => item.getBoundingClientRect().bottom > bounds.top)
      .getAttribute("aria-label");
  });
  await resize(900, 600);
  assert.ok(
    await grid
      .getByRole("option", { name: anchor, exact: true })
      .evaluate((item) => {
        const list = item.closest('[role="listbox"]').getBoundingClientRect();
        const box = item.getBoundingClientRect();
        return box.bottom > list.top && box.top < list.bottom;
      }),
  );
  await grid.press("Home");
  await visible(grid, "A.png");
  await grid.press("End");
  await visible(grid, "C.png");
  console.log(
    "PASS grid edges, selected row and independent scroll anchor through resize",
  );

  await button("Detail view").click();
  const end = await visible(strip, "C.png");
  await scrollAway(strip, "scrollLeft", 32);
  await resize(1280, 800);
  await visible(strip, "C.png");
  await resize(900, 600);
  await visible(strip, "C.png");
  await strip.press("Home");
  const start = await visible(strip, "A.png");
  assert.equal(start.left, end.right);
  const sash = page.getByRole("separator", { name: "Resize filmstrip" });
  await strip.press("End");
  await visible(strip, "C.png");
  await sash.press("ArrowUp");
  await visible(strip, "C.png");
  await page.evaluate(() => window.ui.select(256));
  await visible(strip, "B.png");
  await sash.press("ArrowDown");
  await visible(strip, "B.png");
  await resize(1440, 930);
  await visible(strip, "B.png");
  await resize(900, 600);
  await visible(strip, "B.png");
  console.log(
    "PASS filmstrip edges and visible selection through window and thumbnail size changes",
  );

  const search = page.getByLabel("Search photos");
  await search.fill("B.png");
  await visible(strip, "B.png");
  const only = strip.getByRole("option", { name: "B.png", exact: true });
  assert.equal(await only.getAttribute("aria-posinset"), "1");
  assert.equal(await only.getAttribute("aria-setsize"), "1");
  await search.fill("");
  console.log(
    "PASS virtualized lists retain the active option and report filtered position",
  );
  await button("Show filters").click();
  await frames();
  const hits = await page.evaluate(() => {
    const tab = document
      .querySelector(".next-shell-filters")
      .getBoundingClientRect();
    const title = document
      .querySelector(".next-context-panel .next-panel-heading span")
      .getBoundingClientRect();
    const hit = (x, y) =>
      !!document.elementFromPoint(x, y)?.closest(".next-shell-filters");
    return [
      hit(tab.left + 8, tab.top + 25),
      hit(tab.right - 8, tab.top + 25),
      hit(title.left + 1, title.top + title.height / 2),
      hit(tab.left + tab.width / 2, tab.top + 25),
    ];
  });
  assert.deepEqual(hits, [false, false, false, true]);
  console.log(
    "PASS narrow filter tab admits hits only over its visible controls and clears the panel heading",
  );
});
