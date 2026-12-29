import { build } from "esbuild";
import { chromium } from "playwright-core";
import { mkdtemp, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export async function withEditor(test) {
  const assets = resolve("dist/assets");
  const css = (await readdir(assets)).find((n) => /^index-.*\.css$/.test(n));
  if (!css) throw Error("Run npm run build before the editor replay");
  const { outputFiles } = await build({
    entryPoints: ["scripts/ui/fixture.jsx"],
    bundle: true,
    write: false,
    format: "iife",
    loader: { ".css": "empty", ".png": "dataurl" },
    define: { "process.env.NODE_ENV": '"production"' },
  });
  const directory = await mkdtemp(join(tmpdir(), "extents-ui-"));
  const browser = await chromium.launch({
    ...(process.env.CHROME
      ? { executablePath: process.env.CHROME }
      : { channel: "chrome" }),
    headless: true,
    args: [
      "--disable-background-networking",
      "--disable-component-update",
      "--host-resolver-rules=MAP * ~NOTFOUND",
    ],
  });
  try {
    const doc = join(directory, "index.html");
    await writeFile(
      doc,
      '<!doctype html><html><meta charset=utf-8><link rel="stylesheet" href="' +
        pathToFileURL(join(assets, css)).href +
        '"><body><div id="root"></div></body></html>',
    );
    const page = await browser.newPage({
      viewport: { width: 1440, height: 930 },
      reducedMotion: "reduce",
      offline: true,
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.stack ?? String(e)));
    page.setDefaultTimeout(5000);
    await page.goto(pathToFileURL(doc).href);
    await page.addScriptTag({ content: outputFiles[0].text });
    try {
      await page.waitForFunction(() => window.ui?.state().owner === "A.png");
      await page.evaluate(() => document.fonts.ready);
      await test(page);
    } catch (e) {
      console.error(
        await page.evaluate(() => ({
          state: window.ui?.state(),
          body: document.body.innerText.slice(0, 800),
        })),
        errors,
      );
      throw e;
    }
    if (errors.length) throw Error(errors.join("\n"));
  } finally {
    await browser.close();
    await rm(directory, { recursive: true, force: true });
  }
}
