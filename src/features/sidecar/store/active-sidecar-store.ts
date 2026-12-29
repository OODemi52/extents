import type { Sidecar } from "@/types/sidecar";

import { create } from "zustand";

type ActiveSidecarState = {
  imagePath: string | null;
  sidecar: Sidecar | null;
  dirty: boolean;
  // Only the exposure slider may carry a pending pick across a recipe change.
  pickRevision: number;
  setExposure: (ev: number) => void;
  hydrateSidecar: (imagePath: string, sidecar: Sidecar) => void;
  setSidecar: (sidecar: Sidecar) => void;
  clearSidecar: () => void;
  markDirty: () => void;
  markClean: () => void;
};

export const useActiveSidecarStore = create<ActiveSidecarState>((set) => ({
  imagePath: null,
  sidecar: null,
  dirty: false,

  pickRevision: 0,

  setExposure: (ev) =>
    set((state) => {
      if (!state.imagePath || !state.sidecar || !Number.isFinite(ev))
        return state;

      return {
        sidecar: {
          ...state.sidecar,
          recipe: { ...state.sidecar.recipe, exposure_ev: ev },
        },
        dirty: true,
      };
    }),

  hydrateSidecar: (imagePath, sidecar) =>
    set((state) => ({
      pickRevision: state.pickRevision + 1,
      imagePath,
      sidecar,
      dirty: false,
    })),

  setSidecar: (sidecar) =>
    set((state) => {
      if (!state.imagePath) {
        return {};
      }

      return {
        sidecar,
        pickRevision: state.pickRevision + 1,
        dirty: true,
      };
    }),

  clearSidecar: () =>
    set((state) => ({
      pickRevision: state.pickRevision + 1,
      imagePath: null,
      sidecar: null,
      dirty: false,
    })),

  markDirty: () => set({ dirty: true }),
  markClean: () => set({ dirty: false }),
}));
