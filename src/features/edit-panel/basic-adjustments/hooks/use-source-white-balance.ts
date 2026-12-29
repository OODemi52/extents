import type { EditRecipe } from "@/types/sidecar";

import { useQuery } from "@tanstack/react-query";

import { useRendererSource } from "@/features/interaction-viewport/store/renderer-source";
import { api } from "@/services/api";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

export function useSourceWhiteBalance(path: string | null, recipe: EditRecipe) {
  // A pending preview cannot supply an illuminant. A new decode of the same
  // path gets a new query so it cannot inherit an older null response.
  const requestId = useRendererSource((source) =>
    source?.phase === "ready" && source.path === path ? source.requestId : null,
  );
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
      requestId,
      mode ?? "relative",
      temperature,
      tint,
    ],
    enabled: requestId !== null,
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

  return query.data;
}
