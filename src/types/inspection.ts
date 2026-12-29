import type { EditRecipe, WhiteBalance } from "./sidecar";

export type GamutScopeRequest = {
  path: string;
  processVersion: 2 | 3;
  recipe?: EditRecipe;
};

export type DisplayScopeKind =
  | "histogram"
  | "waveform"
  | "vectorscope"
  | "cie_xy"
  | "cie_uv";
export type DisplayScopeRequest = GamutScopeRequest & {
  kind: DisplayScopeKind;
};

export type DisplayScope = Omit<
  GamutScope,
  "gridWidth" | "gridHeight" | "samples"
> & {
  kind: DisplayScopeKind;
  binWidth: number;
  binHeight: number;
  sampleWidth: number;
  sampleHeight: number;
  // Channel first, then rows from the lowest coordinate upwards.
  counts: number[] | Uint16Array | Uint32Array;
};

// Adjusted linear sRGB and display-linear sRGB from the same source pixel.
export type GamutSample = [
  red: number,
  green: number,
  blue: number,
  displayRed: number,
  displayGreen: number,
  displayBlue: number,
  alpha: number,
];

export type GamutScope = {
  sourcePath: string;
  processVersion: 2 | 3;
  recipe: EditRecipe;
  sourceKind: "RAW" | "Raster";
  sourceWidth: number;
  sourceHeight: number;
  gridWidth: number;
  gridHeight: number;
  samples: GamutSample[];
};

export type WhiteBalanceInspection = {
  mode: WhiteBalance["mode"];
  kelvin: number;
  tint: number;
  asShotKelvin: number;
  asShotTint: number;
  cameraCalibrated: boolean;
};

export type InspectionSnapshot = {
  hasImage: boolean;
  image: ImageInspection | null;
  pipeline: PipelineInspection;
  textures: TextureInspection;
  timings: TimingInspection;
};

export type ImageInspection = {
  sourceKind: string;
  width: number;
  height: number;
  hasTransparency: boolean;
  raw: RawImageInspection | null;
};

export type RawImageInspection = {
  cameraMake: string;
  cameraModel: string;
  bitsPerSample: number;
  sensorDimensions: DimensionsInspection;
  cropArea: RectInspection;
  cfa: CfaPatternInspection;
  sourceBlackLevels: number[];
  sourceWhiteLevels: number[];
  normalizedBlackLevels: number[];
  normalizedWhiteLevels: number[];
  asShotWhiteBalance: number[];
  headroomWhiteBalance: number[];
};

export type DimensionsInspection = {
  width: number;
  height: number;
};

export type RectInspection = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type CfaPatternInspection = {
  name: string;
  width: number;
  height: number;
  cells: CfaCellInspection[];
};

export type CfaCellInspection = {
  code: number;
  label: string;
};

export type PipelineInspection = {
  processVersion?: number;
  developmentSource: string;
  displayIntent: string;
  baseExposureEv: number | null;
  userExposureEv: number;
  cameraWhiteBalance?: number[] | null;
  whiteBalance?: WhiteBalanceInspection | null;
};

export type TextureInspection = {
  source: TextureResourceInspection;
  developmentOutput: TextureResourceInspection;
  adjustmentOutput: TextureResourceInspection;
  displayOutput: TextureResourceInspection;
  surface: TextureResourceInspection;
};

export type TextureResourceInspection = {
  label: string;
  format: string;
  width: number;
  height: number;
};

export type TimingInspection = {
  inputBuildMs: number | null;
};
