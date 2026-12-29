import { useEffect } from "react";

import { isSelected } from "../selection";
import { useActiveSidecarStore } from "../store/active-sidecar-store";

import { api } from "@/services/api";

export function useSyncActiveSidecar() {
  const sidecar = useActiveSidecarStore((state) => state.sidecar);
  const path = useActiveSidecarStore((state) => state.imagePath);

  useEffect(() => {
    if (sidecar === null || path === null || !isSelected(path)) {
      return;
    }

    api.sidecar
      .syncSidecar({ path, sidecar })
      .catch((error) =>
        console.error("[active-sidecar] Failed to sync active sidecar:", error),
      );
  }, [path, sidecar]);
}
