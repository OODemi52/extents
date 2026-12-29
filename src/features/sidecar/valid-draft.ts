import type { EditRecipe } from "@/types/sidecar";

import { DEFAULT_EDIT_RECIPE, WHITE_BALANCE_PRESETS } from "@/types/sidecar";

function inRange(value: unknown, low: number, high: number) {
  return typeof value === "number" && value >= low && value <= high;
}

function validBalance(value: unknown) {
  if (value === undefined) return true;
  if (!value || typeof value !== "object" || !("mode" in value)) return false;
  if (value.mode === "custom")
    return (
      Object.keys(value).length === 3 &&
      "kelvin" in value &&
      inRange(value.kelvin, 2000, 50000) &&
      "tint" in value &&
      inRange(value.tint, -150, 150)
    );

  return (
    Object.keys(value).length === 1 &&
    WHITE_BALANCE_PRESETS.some((preset) => preset === value.mode)
  );
}

// Stored drafts originate from complete desktop documents. Reject partial
// or damaged data before it reaches a control. Rust still validates saves.
export function validDraftRecipe(value: unknown): value is EditRecipe {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const fields = Object.keys(DEFAULT_EDIT_RECIPE);
  const recipe = value as Record<string, unknown>;

  if (
    !Object.keys(recipe).every(
      (key) => key === "white_balance" || fields.includes(key),
    )
  )
    return false;
  if (!validBalance(recipe.white_balance)) return false;

  return fields.every((key) => {
    const n = recipe[key];

    if (key !== "exposure_ev") return inRange(n, -100, 100);
    // A CLI recipe can have a valid exposure beyond the slider's ±5 stops.
    if (typeof n !== "number") return false;
    const gain = Math.fround(2 ** Math.fround(n));

    return Number.isFinite(gain) && gain > 0;
  });
}
