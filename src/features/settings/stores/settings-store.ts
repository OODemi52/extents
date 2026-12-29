import { useSyncExternalStore } from "react";
import { create } from "zustand";

type FrameMaterial = "frost" | "solid";

interface SettingsStore {
  frameMaterial: FrameMaterial;
  setFrameMaterial: (material: FrameMaterial) => void;
  isSettingsModalOpen: boolean;
  openSettingsModal: () => void;
  closeSettingsModal: () => void;
}

const materialKey = "extents-frame-material";

function readMaterial(): FrameMaterial {
  try {
    return localStorage.getItem(materialKey) === "solid" ? "solid" : "frost";
  } catch {
    return "frost";
  }
}

export const useSettingsStore = create<SettingsStore>((set) => ({
  frameMaterial: readMaterial(),
  setFrameMaterial(frameMaterial) {
    set({ frameMaterial });
    try {
      localStorage.setItem(materialKey, frameMaterial);
    } catch {
      // Keep the session preference when device storage is unavailable.
    }
  },
  isSettingsModalOpen: false,
  openSettingsModal: () => set({ isSettingsModalOpen: true }),
  closeSettingsModal: () => set({ isSettingsModalOpen: false }),
}));

const reducedTransparency = "(prefers-reduced-transparency: reduce)";

function subscribe(listener: () => void) {
  const query = window.matchMedia(reducedTransparency);

  query.addEventListener("change", listener);

  return () => query.removeEventListener("change", listener);
}

export function useFrameMaterial() {
  const preference = useSettingsStore((state) => state.frameMaterial);
  const reduced = useSyncExternalStore(
    subscribe,
    () => window.matchMedia(reducedTransparency).matches,
  );

  // An OS accessibility change must never overwrite the saved preference.
  return { material: reduced ? "solid" : preference, reduced };
}
