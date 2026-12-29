import type { DisplayScope } from "@/types/inspection";
import type { DensityMode } from "./scopes-panel";

type RGB = [number, number, number];
export type ChromaticityMode = "cie_xy" | "cie_uv";
type ColorMode = ChromaticityMode | "vectorscope";
const palettes = new Map<string, Uint8ClampedArray>();
const washes = new Map<ChromaticityMode, HTMLCanvasElement>();

function displayCode(linear: number) {
  return linear <= 0.0031308
    ? 12.92 * linear
    : 1.055 * linear ** (1 / 2.4) - 0.055;
}

// Positions refer to chroma only. Choose the brightest sRGB color at that
// chroma; original pixel brightness cannot be recovered from a density bin.
function chromaColor(mode: ColorMode, u: number, v: number): RGB {
  if (mode === "vectorscope") {
    const r = 2 * (1 - 0.2126) * (v - 0.5),
      b = 2 * (1 - 0.0722) * (u - 0.5);
    const g = -(0.2126 * r + 0.0722 * b) / 0.7152;
    const peak = Math.max(r, g, b),
      span = Math.max(1, peak - Math.min(r, g, b));

    return [
      1 + (r - peak) / span,
      1 + (g - peak) / span,
      1 + (b - peak) / span,
    ];
  }
  let x = u * 0.8,
    y = v * 0.9;

  if (mode === "cie_uv") {
    const up = u * 0.65,
      vp = v * 0.65,
      den = 6 * up - 16 * vp + 12;

    x = (9 * up) / den;
    y = (4 * vp) / den;
  }
  // [x,y,1-x-y] is proportional to XYZ. D65 XYZ -> linear sRGB.
  const z = 1 - x - y;
  const r = 3.24096994 * x - 1.53738318 * y - 0.49861076 * z;
  const g = -0.96924364 * x + 1.8759675 * y + 0.04155506 * z;
  const b = 0.05563008 * x - 0.20397696 * y + 1.05697151 * z;
  const peak = Math.max(r, g, b);

  if (peak <= 0) return [0, 0, 0];

  return [
    displayCode(Math.max(0, r) / peak),
    displayCode(Math.max(0, g) / peak),
    displayCode(Math.max(0, b) / peak),
  ];
}

function palette(mode: ColorMode, w: number, h: number) {
  const key = mode + ":" + w + "x" + h;
  const existing = palettes.get(key);

  if (existing) return existing;
  const result = new Uint8ClampedArray(w * h * 3);

  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const rgb = chromaColor(mode, (x + 0.5) / w, (y + 0.5) / h),
        i = 3 * (y * w + x);

      result[i] = rgb[0] * 255;
      result[i + 1] = rgb[1] * 255;
      result[i + 2] = rgb[2] * 255;
    }
  palettes.set(key, result);

  return result;
}

function surface(width: number, height: number) {
  const canvas = document.createElement("canvas");

  canvas.width = width;
  canvas.height = height;

  return canvas;
}

// A faint field inside the precisely clipped sRGB triangle distinguishes the
// color reference from the much brighter observed samples.
export function chromaticityWash(mode: ChromaticityMode) {
  const existing = washes.get(mode);

  if (existing) return existing;
  const size = 160,
    image = surface(size, size),
    colors = palette(mode, size, size);
  const ctx = image.getContext("2d");

  if (ctx) {
    const buffer = ctx.createImageData(size, size);

    for (let y = 0; y < size; y++)
      for (let x = 0; x < size; x++) {
        const i = (y * size + x) * 3,
          j = ((size - 1 - y) * size + x) * 4;

        buffer.data[j] = colors[i];
        buffer.data[j + 1] = colors[i + 1];
        buffer.data[j + 2] = colors[i + 2];
        buffer.data[j + 3] = 34;
      }
    ctx.putImageData(buffer, 0, 0);
  }
  washes.set(mode, image);

  return image;
}

export function densityImages(
  scope: DisplayScope,
  mode: DensityMode,
  luma: boolean,
) {
  const w = scope.binWidth,
    h = scope.binHeight,
    area = w * h;
  const rgb = mode === "waveform" || mode === "parade",
    monochrome = mode === "waveform" && luma;
  const from = monochrome ? 3 : 0,
    planes = rgb && !monochrome ? 3 : 1;
  const colors = rgb ? null : palette(mode, w, h);
  let peak = 1;

  for (let i = from * area; i < (from + planes) * area; i++)
    peak = Math.max(peak, scope.counts[i]);
  const gain = 205 / Math.log1p(peak);
  const strength = (hits: number) =>
    hits > 0 ? 50 + gain * Math.log1p(hits) : 0;
  const images: HTMLCanvasElement[] = [];

  for (let panel = 0; panel < (mode === "parade" ? 3 : 1); panel++) {
    const image = surface(w, h),
      ctx = image.getContext("2d");

    images.push(image);
    if (!ctx) continue;
    const buffer = ctx.createImageData(w, h),
      bytes = buffer.data;

    for (let y = 0; y < h; y++)
      for (let x = 0; x < w; x++) {
        const i = y * w + x,
          j = ((h - 1 - y) * w + x) * 4;

        if (mode === "waveform" && !monochrome) {
          const r = strength(scope.counts[i]),
            g = strength(scope.counts[area + i]),
            b = strength(scope.counts[2 * area + i]);
          const alpha = Math.max(r, g, b);

          if (!alpha) continue;
          // ImageData takes unpremultiplied color. Premultiplied traces add per channel.
          bytes[j] = (255 * r) / alpha;
          bytes[j + 1] = (255 * g) / alpha;
          bytes[j + 2] = (255 * b) / alpha;
          bytes[j + 3] = alpha;
        } else {
          const hits =
            scope.counts[(mode === "parade" ? panel : from) * area + i];

          if (!hits) continue;
          if (colors) {
            bytes[j] = colors[3 * i];
            bytes[j + 1] = colors[3 * i + 1];
            bytes[j + 2] = colors[3 * i + 2];
          } else if (mode === "parade") bytes[j + panel] = 255;
          else {
            bytes[j] = 255;
            bytes[j + 1] = 255;
            bytes[j + 2] = 255;
          }
          bytes[j + 3] = strength(hits);
        }
      }
    ctx.putImageData(buffer, 0, 0);
  }

  return images;
}
