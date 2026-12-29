import { useState } from "react";

import { forgetDraft } from "./draft";
import { retrySave } from "./hooks/use-save-active-sidecar";
import { useActiveSidecarStore as edits } from "./store/active-sidecar-store";

export function SaveNotice() {
  const saveError = edits((s) => s.saveError);
  const loadError = edits((s) => s.loadError);
  const saving = edits((s) => s.saving);
  const path = edits((s) => s.imagePath);

  if (!saveError && !loadError) return null;

  return (
    <Recovery
      key={path ?? "load"}
      {...{ saveError, loadError, saving, path }}
    />
  );
}

function Recovery({
  saveError,
  loadError,
  saving,
  path,
}: {
  saveError: string | null;
  loadError: string | null;
  saving: boolean;
  path: string | null;
}) {
  const recipe = edits((s) => s.sidecar?.recipe);
  const [confirm, setConfirm] = useState(false);
  const [showDraft, setShowDraft] = useState(false);

  const discard = () => {
    const now = edits.getState();

    if (!path || now.imagePath !== path || now.saving) return;
    if (!confirm) {
      setConfirm(true);

      return;
    }
    forgetDraft(path);
    now.clearSidecar();
    now.requestReload();
    setConfirm(false);
    setShowDraft(false);
  };

  return (
    <aside
      aria-label="Edit recovery"
      className="fixed left-1/2 top-14 z-[110] w-[min(440px,90vw)] -translate-x-1/2 rounded-xl border border-white/20 bg-zinc-900 p-4 text-sm text-zinc-100 shadow-xl select-text"
    >
      <div role="alert">
        <strong>
          {saveError
            ? "Unsaved edits · " + path?.split(/[/\\]/).pop()
            : "Unable to open edits"}
        </strong>
        <p className="mt-1 text-xs text-zinc-300 [overflow-wrap:anywhere]">
          {saveError ?? loadError}
        </p>
      </div>
      {showDraft && saveError && (
        <textarea
          readOnly
          aria-label="Unsaved recipe"
          className="my-2 h-40 w-full rounded bg-black/30 p-2 font-mono text-xs"
          value={JSON.stringify(recipe, null, 2)}
          onFocus={(e) => e.target.select()}
        />
      )}
      <div className="mt-3 flex flex-wrap gap-3 text-xs">
        <button
          className="rounded bg-zinc-100 px-3 py-1.5 text-zinc-900"
          disabled={saving}
          type="button"
          onClick={() => {
            setConfirm(false);
            if (saveError) void retrySave();
            else edits.getState().requestReload();
          }}
        >
          {saving ? "Saving…" : saveError ? "Retry save" : "Retry loading"}
        </button>
        {saveError && (
          <>
            <button type="button" onClick={() => setShowDraft(!showDraft)}>
              {showDraft ? "Hide recipe" : "View recipe"}
            </button>
            <button
              className="text-amber-200"
              disabled={saving}
              type="button"
              onClick={discard}
            >
              {confirm ? "Confirm discard" : "Discard draft…"}
            </button>
            {confirm && (
              <button type="button" onClick={() => setConfirm(false)}>
                Cancel
              </button>
            )}
          </>
        )}
      </div>
    </aside>
  );
}
