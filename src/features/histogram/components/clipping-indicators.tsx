import type { DisplayScope } from "@/types/inspection";

import { useEffect, useId } from "react";
import { create } from "zustand";

import { api } from "@/services/api";

const sides = ["shadows", "highlights"] as const;

type Side = (typeof sides)[number];
type Preview = {
  pinned: Record<Side, boolean>;
  hover: { owner: string; side: Side } | null;
};

const usePreview = create<Preview>(() => ({
  pinned: { shadows: false, highlights: false },
  hover: null,
}));

function enabled(state: Preview, side: Side) {
  return state.pinned[side] || state.hover?.side === side;
}

// The inspector and edit panel can both show a histogram. They control one viewer.
let pending = Promise.resolve();
let revision = 0;

usePreview.subscribe((state, previous) => {
  if (sides.every((side) => enabled(state, side) === enabled(previous, side)))
    return;
  const request = ++revision;

  pending = pending
    .then(async () => {
      if (request !== revision) return;
      await api.renderer.setClippingPreview({
        shadows: enabled(state, "shadows"),
        highlights: enabled(state, "highlights"),
      });
    })
    .catch((error) => window.reportError(error));
});

function clearHover(owner: string) {
  if (usePreview.getState().hover?.owner === owner)
    usePreview.setState({ hover: null });
}

function channelColor(scope: DisplayScope, side: Side) {
  const width = scope.binWidth;
  const endpoint = side === "shadows" ? 0 : width - 1;
  const channels = [0, 1, 2].map((c) => scope.counts[c * width + endpoint] > 0);

  if (!channels.some(Boolean)) return undefined;

  return `rgb(${channels.map((present) => (present ? 240 : 76)).join(",")})`;
}

export function ClippingIndicators({ scope }: { scope: DisplayScope }) {
  const owner = useId();
  const pinned = usePreview((state) => state.pinned);

  useEffect(() => () => clearHover(owner), [owner]);

  return (
    <div className="histogram-clipping">
      {sides.map((side) => (
        <button
          key={side}
          aria-label={
            side === "shadows"
              ? "Show shadow clipping"
              : "Show highlight clipping"
          }
          aria-pressed={pinned[side]}
          style={{ color: channelColor(scope, side) }}
          title={
            side === "shadows"
              ? "Output shadow clipping · hover to preview, click to pin"
              : "Output highlight clipping · hover to preview, click to pin"
          }
          type="button"
          onClick={() =>
            usePreview.setState((state) => ({
              pinned: { ...state.pinned, [side]: !state.pinned[side] },
            }))
          }
          onPointerEnter={(event) => {
            if (event.pointerType !== "touch")
              usePreview.setState({ hover: { owner, side } });
          }}
          onPointerLeave={() => clearHover(owner)}
        >
          <span aria-hidden="true">▴</span>
        </button>
      ))}
    </div>
  );
}
