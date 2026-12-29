import type { EditRecipe } from "@/types/sidecar";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { useEffect } from "react";

import { api } from "@/services/api";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

export function useSourceWhiteBalance(path: string | null, recipe: EditRecipe) {
  const client = useQueryClient();
  // Custom values already live in the recipe. Only their reset point needs the source.
  const selected = recipe.white_balance;
  const temperature = selected ? 0 : recipe.temperature;
  const tint = selected ? 0 : recipe.tint;
  const mode =
    selected?.mode === "custom" || (!selected && !temperature && !tint)
      ? "as_shot"
      : selected?.mode;
  const query = useQuery({
    queryKey: [
      "source-white-balance",
      path,
      mode ?? "relative",
      temperature,
      tint,
    ],
    enabled: Boolean(path),
    staleTime: Infinity,
    queryFn: () =>
      path
        ? api.renderer.getSourceWhiteBalance({
            path,
            recipe: {
              ...DEFAULT_EDIT_RECIPE,
              temperature,
              tint,
              ...(mode && { white_balance: { mode } }),
            },
          })
        : null,
  });

  useEffect(() => {
    if (!path) return;
    let current = true;
    const refresh = () => {
      if (current)
        void client.invalidateQueries({
          queryKey: ["source-white-balance", path],
        });
    };
    const subscription = listen<string>(
      "renderer-source-ready",
      ({ payload }) => {
        if (payload === path) refresh();
      },
    );

    // The full RAW may have arrived between the first query and listener registration.
    void subscription.then(refresh);

    return () => {
      current = false;
      void subscription.then((unlisten) => unlisten());
    };
  }, [client, path]);

  return query.data;
}
