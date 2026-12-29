import type { Sidecar } from "@/types/sidecar";

import { create } from "zustand";

type ActiveSidecarState = {
  imagePath: string | null;
  sidecar: Sidecar | null;
  dirty: boolean;
  saving: boolean;
  saveError: string | null;
  loadError: string | null;
  reload: number;
  session: number;
  // Only the exposure slider may carry a pending pick across a recipe change.
  pickRevision: number;
  setExposure: (ev: number) => void;
  hydrateSidecar: (imagePath: string, sidecar: Sidecar) => void;
  setSidecar: (sidecar: Sidecar) => void;
  clearSidecar: () => void;
  requestReload: () => void;
};

export const useActiveSidecarStore = create<ActiveSidecarState>((set) => ({
  imagePath: null,
  sidecar: null,
  dirty: false,
  saving: false,
  saveError: null,
  loadError: null,
  reload: 0,
  session: 0,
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
      session: state.session + 1,
      saving: false,
      saveError: null,
      loadError: null,
      imagePath,
      sidecar,
      dirty: false,
    })),

  setSidecar: (sidecar) =>
    set((state) => {
      if (!state.imagePath || sidecar.source.path_hint !== state.imagePath) {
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
      session: state.session + 1,
      saving: false,
      saveError: null,
      loadError: null,
      imagePath: null,
      sidecar: null,
      dirty: false,
    })),

  requestReload: () => set((state) => ({ reload: state.reload + 1 })),
}));
