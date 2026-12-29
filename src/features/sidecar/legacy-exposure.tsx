import { useState } from "react";

import { useActiveSidecarStore as edits } from "./store/active-sidecar-store";

type Props = {
  apply: (ev: number) => void;
};

// This component is mounted only for a ready photo, keyed by edit session.
export function LegacyExposure({ apply }: Props) {
  const [dismissed, setDismissed] = useState(false);
  const exposure = edits((s) => {
    if (s.dirty || s.saving || s.sidecar?.revision.document != null) return;

    return s.sidecar?.previous_exposure;
  });

  if (dismissed || exposure === undefined) return null;

  return (
    <div className="flex items-center justify-between gap-2 px-3 py-2 text-xs">
      <button
        className="text-left underline underline-offset-2"
        type="button"
        onClick={() => apply(exposure)}
      >
        Import previous exposure ({exposure > 0 ? "+" : ""}
        {exposure} EV)
      </button>
      <button type="button" onClick={() => setDismissed(true)}>
        Dismiss
      </button>
    </div>
  );
}
