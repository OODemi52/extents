import { writeFile } from "node:fs/promises";
import { basename, join } from "node:path";

// Once bytes were committed, a failed attachment or log cannot turn the save
// into a failure. Keep warnings with the receipt so the client needn't retry.
export async function reportOutcome(record, label, write) {
  try {
    await write();
  } catch (error) {
    if (!record.saved && !record.error) throw error;
    (record.warnings ??= []).push(
      label + ": " + (error.message ?? String(error)),
    );
  }
}

export function previewInfo(preview) {
  return {
    preview_id: preview.id,
    recipe: preview.recipe,
    width: preview.width,
    height: preview.height,
    colorSpace: preview.colorSpace,
    sourceDimensions: {
      width: preview.image?.width,
      height: preview.image?.height,
    },
    sourceKind: preview.image?.sourceKind,
    pipeline: preview.pipeline,
  };
}

const escapeHtml = (value) =>
  String(value).replace(
    /[&<>"']/g,
    (c) =>
      ({
        "&": "&amp;",
        "<": "&lt;",
        ">": "&gt;",
        '"': "&quot;",
        "'": "&#39;",
      })[c],
  );

export async function reviewPage(
  directory,
  result,
  { overwrite = false } = {},
) {
  const baseline = result.previews[0];
  if (!baseline) return;
  const chosen = result.previews.find((p) => p.id === result.selectedPreviewId);
  const shown = chosen
    ? [baseline, ...(chosen.id === baseline.id ? [] : [chosen])]
    : result.previews;
  const figures = shown
    .map(
      (p) => `<figure><figcaption>${escapeHtml(p.id)}</figcaption>
    <img src="${escapeHtml(basename(p.path))}" alt="${escapeHtml(p.id)}">
    <pre>${escapeHtml(JSON.stringify(p.recipe, null, 2))}</pre></figure>`,
    )
    .join("\n");
  await writeFile(
    join(directory, "review.html"),
    `<!doctype html><html lang="en"><meta charset="utf-8">
    <meta name="viewport" content="width=device-width,initial-scale=1"><title>Extents editing run</title>
    <style>body{margin:2rem;background:#171717;color:#eee;font:16px system-ui}main{display:flex;flex-wrap:wrap;gap:1rem}figure{margin:0;flex:1 1 32rem}img{width:100%;height:auto}pre{font-size:13px}p{max-width:75ch}figcaption{margin:1rem 0}</style>
    <h1>Extents editing run</h1><p>${escapeHtml(result.instruction)}</p>
    <p>Status: ${escapeHtml(result.status)} · Sidecar saved: ${escapeHtml(result.saved)}</p>
    <p>${escapeHtml(result.summary ?? "No final result selected.")}</p>
    ${result.error ? `<p>${escapeHtml(result.error)}</p>` : ""}<main>${figures}</main></html>`,
    { flag: overwrite ? "w" : "wx" },
  );
}
