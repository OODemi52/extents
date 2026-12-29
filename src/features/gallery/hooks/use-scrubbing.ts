import { useCallback } from "react";

import { useImageStore } from "@/store/image-store";

// Grid, Detail and Inspector drive the same scrubbing flag. Its last timer
// must settle even if the originating view unmounts during navigation.
let settleTimer: number | undefined;

export function useScrubbing(settleDelay = 250) {
  const startScrubbing = useCallback(() => {
    const store = useImageStore.getState();

    if (!store.isScrubbing) store.setIsScrubbing(true);
    window.clearTimeout(settleTimer);
    settleTimer = window.setTimeout(() => {
      settleTimer = undefined;
      useImageStore.getState().setIsScrubbing(false);
    }, settleDelay);
  }, [settleDelay]);

  return { startScrubbing };
}
