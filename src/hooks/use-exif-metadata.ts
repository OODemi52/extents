import { useEffect } from "react";

import { api } from "@/services/api";
import { useImageStore } from "@/store/image-store";
import { useExifStore } from "@/store/exif-store";

export function useExifMetadata() {
  const paths = useImageStore((state) =>
    state.isLoading ? null : state.filePaths,
  );
  const setEntries = useExifStore((state) => state.setEntries);
  const clearEntries = useExifStore((state) => state.clearEntries);

  useEffect(() => {
    if (!paths?.length) {
      if (paths) {
        clearEntries();
      }

      return;
    }

    let cancelled = false;

    api.exif
      .getExifMetadata({ paths })
      .then((rows) => {
        if (cancelled) return;
        setEntries(rows);
      })
      .catch((error) => {
        console.error("[exif] hydrate failed", error);
      });

    return () => {
      cancelled = true;
    };
  }, [paths, setEntries, clearEntries]);
}
