import type { AdjustmentField } from "@/types/sidecar";

import { useCallback, useRef } from "react";

import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

export function useBasicAdjustments(active = true) {
  const retainedSidecarRef = useRef(useActiveSidecarStore.getState().sidecar);
  const sidecar = useActiveSidecarStore((state) =>
    active ? state.sidecar : retainedSidecarRef.current,
  );

  if (active) retainedSidecarRef.current = sidecar;

  const setAdjustment = useCallback(
    (field: AdjustmentField, value: number) => {
      if (!active || !Number.isFinite(value)) return;
      const state = useActiveSidecarStore.getState();

      if (!state.sidecar) return;
      if (field === "exposure_ev") return state.setExposure(value);
      state.setSidecar({
        ...state.sidecar,
        recipe: { ...state.sidecar.recipe, [field]: value },
      });
    },
    [active],
  );

  return { recipe: sidecar?.recipe ?? DEFAULT_EDIT_RECIPE, setAdjustment };
}
