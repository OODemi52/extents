import type { AdjustmentField, EditRecipe, Sidecar } from "@/types/sidecar";

import { validDraftRecipe } from "./valid-draft";

import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

// Only a recipe and its starting revision are kept locally, never photo bytes.
// A failed recovery must not prevent a normal disk read or a later retry.
const prefix = "extents.edit-draft.1:";

export function keepDraft(path: string, document: Sidecar) {
  try {
    const { recipe, revision } = document;

    localStorage.setItem(prefix + path, JSON.stringify({ recipe, revision }));
  } catch {
    // Private browsing and a full disk can disable local storage. The open
    // editor keeps the draft in memory and refuses to close after a failed save.
  }
}

export function forgetDraft(path: string) {
  try {
    localStorage.removeItem(prefix + path);
  } catch {
    // A matching draft is ignored on the next successful open.
  }
}

// A save can finish before the webview receives its receipt. Rust can emit
// the same fields in a different order from the JavaScript draft.
function sameRecipe(a: EditRecipe, b: EditRecipe) {
  const fields = Object.keys(DEFAULT_EDIT_RECIPE) as AdjustmentField[];

  if (!fields.every((key) => a[key] === b[key])) return false;
  const left = a.white_balance;
  const right = b.white_balance;

  if (left?.mode === "custom" && right?.mode === "custom")
    return left.kelvin === right.kelvin && left.tint === right.tint;

  return left?.mode === right?.mode && left?.mode !== "custom";
}

export function recoveredDraft(path: string, saved: Sidecar): Sidecar | null {
  try {
    const raw = localStorage.getItem(prefix + path);

    if (!raw) return null;
    const draft = JSON.parse(raw);

    if (
      !draft?.revision?.source ||
      draft.revision.source !== saved.revision.source ||
      !(
        draft.revision.document === null ||
        typeof draft.revision.document === "string"
      ) ||
      !validDraftRecipe(draft.recipe)
    )
      return null;
    if (sameRecipe(draft.recipe, saved.recipe)) {
      forgetDraft(path);

      return null;
    }

    // Keep the draft's original revision, even if another writer has saved
    // since. A retry must still go through the same conflict check.
    return { ...saved, recipe: draft.recipe, revision: draft.revision };
  } catch {
    return null;
  }
}
