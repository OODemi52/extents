export const WHITE_BALANCE_PRESETS = [
  "as_shot",
  "auto",
  "daylight",
  "cloudy",
  "shade",
  "tungsten",
  "fluorescent",
  "flash",
] as const;

export type WhiteBalancePreset = (typeof WHITE_BALANCE_PRESETS)[number];

export type WhiteBalance =
  | { mode: WhiteBalancePreset }
  | { mode: "custom"; kelvin: number; tint: number };

export type EditRecipe = {
  exposure_ev: number;
  contrast: number;
  highlights: number;
  shadows: number;
  whites: number;
  blacks: number;
  temperature: number;
  tint: number;
  vibrance: number;
  saturation: number;
  white_balance?: WhiteBalance;
};

export type AdjustmentField = Exclude<keyof EditRecipe, "white_balance">;

export type SidecarAppInfo = {
  name: string;
  version: string;
};

export type SidecarSourceInfo = {
  path_hint: string;
};

export type EditRevision = { source: string; document: string | null };

export type Sidecar = {
  revision: EditRevision;
  previous_exposure?: number;
  version: number;
  process_version: number;
  updated_at: string;
  app: SidecarAppInfo;
  source: SidecarSourceInfo;
  recipe: EditRecipe;
};

export const DEFAULT_EDIT_RECIPE: EditRecipe = {
  exposure_ev: 0,
  contrast: 0,
  highlights: 0,
  shadows: 0,
  whites: 0,
  blacks: 0,
  temperature: 0,
  tint: 0,
  vibrance: 0,
  saturation: 0,
};
