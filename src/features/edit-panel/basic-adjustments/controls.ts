import type { AdjustmentField } from "@/types/sidecar";

type AdjustmentControl = {
  field: AdjustmentField;
  label: string;
  range: number;
  step: number;
  trackColor?: string;
};

export const TONAL_CONTROLS: AdjustmentControl[] = [
  { field: "exposure_ev", label: "Exposure", range: 5, step: 0.01 },
  { field: "contrast", label: "Contrast", range: 100, step: 1 },
  { field: "highlights", label: "Highlights", range: 100, step: 1 },
  { field: "shadows", label: "Shadows", range: 100, step: 1 },
  { field: "whites", label: "Whites", range: 100, step: 1 },
  { field: "blacks", label: "Blacks", range: 100, step: 1 },
];

export const COLOR_CONTROLS: AdjustmentControl[] = [
  {
    field: "vibrance",
    label: "Vibrance",
    range: 100,
    step: 1,
    trackColor: "vibrance",
  },
  {
    field: "saturation",
    label: "Saturation",
    range: 100,
    step: 1,
    trackColor: "saturation",
  },
];
