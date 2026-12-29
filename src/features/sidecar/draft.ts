import type { Sidecar } from "@/types/sidecar";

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

export function recoveredDraft(path: string, saved: Sidecar): Sidecar | null {
  try {
    const raw = localStorage.getItem(prefix + path);
    if (!raw) return null;
    const draft = JSON.parse(raw);
    if (
      !draft?.revision?.source ||
      draft.revision.source !== saved.revision.source ||
      !draft.recipe ||
      typeof draft.recipe !== "object"
    )
      return null;
    if (JSON.stringify(draft.recipe) === JSON.stringify(saved.recipe)) {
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
