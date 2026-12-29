import type { AdjustmentField } from "@/types/sidecar";

import { useCallback, useRef } from "react";

import {
  sourceIsReady,
  useRendererSource,
} from "@/features/interaction-viewport/store/renderer-source";
import { isSelected, selectedPhoto } from "@/features/sidecar/selection";
import { useImageStore } from "@/store/image-store";
import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

export function useBasicAdjustments(active = true) {
  const selected = useImageStore(selectedPhoto);
  const developed = useRendererSource(
    (source) => source?.phase === "ready" && source.path === selected,
  );
  const owner = useActiveSidecarStore((s) => s.imagePath);
  const session = useActiveSidecarStore((s) => s.session);
  const retainedSidecarRef = useRef(useActiveSidecarStore.getState().sidecar);
  const sidecar = useActiveSidecarStore((state) =>
    active ? state.sidecar : retainedSidecarRef.current,
  );

  if (active) retainedSidecarRef.current = sidecar;

  const setAdjustment = useCallback(
    (field: AdjustmentField, value: number) => {
      if (!active || !Number.isFinite(value)) return;
      const state = useActiveSidecarStore.getState();

      if (
        !state.sidecar ||
        !isSelected(state.imagePath) ||
        !sourceIsReady(state.imagePath) ||
        state.imagePath !== selected ||
        state.session !== session
      )
        return;
      if (field === "exposure_ev") return state.setExposure(value);
      state.setSidecar({
        ...state.sidecar,
        recipe: { ...state.sidecar.recipe, [field]: value },
      });
    },
    [active, selected, session],
  );

  const assigned = Boolean(active && sidecar && selected && selected === owner);

  return {
    ready: assigned && developed,
    session,
    recipe:
      (assigned || !active) && sidecar ? sidecar.recipe : DEFAULT_EDIT_RECIPE,
    setAdjustment,
  };
}
