import { useSyncExternalStore } from "react";

const MIN_WORKSPACE_WIDTH = 180;

const subscribe = (listener: () => void) => {
  window.addEventListener("resize", listener);

  return () => window.removeEventListener("resize", listener);
};

export function usePanelWidthLimit(maxWidth: number, minWidth: number) {
  // A resize only needs to re-render a panel when its size limit changes.
  return useSyncExternalStore(subscribe, () => {
    const budget = Math.floor((window.innerWidth - MIN_WORKSPACE_WIDTH) / 2);

    return Math.min(maxWidth, Math.max(minWidth, budget));
  });
}
