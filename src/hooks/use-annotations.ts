import { useEffect } from "react";

import { api } from "@/services/api";
import { useFlagStore } from "@/features/annotate/flagging/store/use-flagging-store";
import { useRatingStore } from "@/features/annotate/rating/store/use-rating-store";
import { useImageStore } from "@/store/image-store";

export function useAnnotations() {
  const paths = useImageStore((state) =>
    state.isLoading ? null : state.filePaths,
  );

  useEffect(() => {
    if (!paths?.length) return;

    let cancelled = false;

    api.annotations
      .getAnnotations({ paths })
      .then((rows) => {
        if (cancelled) return;
        const flags: Record<string, any> = {};
        const ratings: Record<string, any> = {};

        rows.forEach((row) => {
          flags[row.file_path] = row.flag;
          ratings[row.file_path] = row.rating;
        });

        useFlagStore.getState().hydrateFlags(flags);
        useRatingStore.getState().hydrateRatings(ratings);
      })
      .catch((err) => {
        console.error("[metadata] hydrate failed", err);
      });

    return () => {
      cancelled = true;
    };
  }, [paths]);
}
