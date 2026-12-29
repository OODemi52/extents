import type { AdjustmentField } from "@/types/sidecar";

import { useCallback, useRef } from "react";

import { isSelected, selectedPhoto } from "@/features/sidecar/selection";
import { useImageStore } from "@/store/image-store";
import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

export function useBasicAdjustments(active = true) {
  const selected = useImageStore(selectedPhoto);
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

  const ready = Boolean(active && sidecar && selected && selected === owner);
  return {
    ready,
    session,
    recipe:
      (ready || !active) && sidecar ? sidecar.recipe : DEFAULT_EDIT_RECIPE,
    setAdjustment,
  };
}
