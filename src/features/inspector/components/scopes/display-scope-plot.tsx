import type { DisplayScope } from "@/types/inspection";
import type { DensityMode } from "./scopes-panel";

import { useCallback, useMemo } from "react";

import { chromaticityWash, densityImages } from "./scope-density";
import locus from "./spectral-locus.json";
import { resizeScopeCanvas, useScopeCanvas } from "./use-scope-canvas";

type Vec2 = [number, number];
type RGB = [number, number, number];
type Box = { x: number; y: number; w: number; h: number };
const CHANNELS: RGB[] = [
  [249, 135, 132],
  [132, 218, 155],
  [133, 169, 255],
];
const GRID = "#45474d";
const TYPE = "#b4b7bf";

function line(ctx: CanvasRenderingContext2D, a: Vec2, b: Vec2, color = GRID) {
  ctx.strokeStyle = color;
  ctx.beginPath();
  ctx.moveTo(...a);
  ctx.lineTo(...b);
  ctx.stroke();
}

function label(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  align: CanvasTextAlign = "center",
  color = TYPE,
) {
  ctx.textAlign = align;
  ctx.fillStyle = color;
  ctx.fillText(text, x, y);
}

function waveform(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  parade: boolean,
  imgs: HTMLCanvasElement[],
) {
  const x = 22,
    y = 10,
    w = width - x - 7,
    h = height - y - (parade ? 19 : 8);
  const panels = parade ? 3 : 1,
    gap = 3,
    panelWidth = (w - gap * (panels - 1)) / panels;

  for (const code of [0, 128, 255]) {
    const level = y + h - (h * code) / 255;

    line(ctx, [x, level], [x + w, level]);
    label(ctx, String(code), x - 3, level + 3, "right");
  }
  for (let i = 0; i < panels; i++) {
    const left = x + i * (panelWidth + gap);

    if (imgs[i]) ctx.drawImage(imgs[i], left, y, panelWidth, h);
    if (parade) {
      if (i) line(ctx, [left - gap / 2, y], [left - gap / 2, y + h]);
      label(
        ctx,
        ["R", "G", "B"][i],
        left + panelWidth / 2,
        height - 5,
        "center",
        `rgb(${CHANNELS[i].join(",")})`,
      );
    }
  }
}

const TARGETS: [string, RGB, string][] = [
  ["R", [0.75, 0, 0], "#ee9794"],
  ["Y", [0.75, 0.75, 0], "#d9c785"],
  ["G", [0, 0.75, 0], "#91cba4"],
  ["C", [0, 0.75, 0.75], "#80cbd3"],
  ["B", [0, 0, 0.75], "#93acf0"],
  ["M", [0.75, 0, 0.75], "#d994d7"],
];

function clipBox(ctx: CanvasRenderingContext2D, { x, y, w, h }: Box) {
  ctx.beginPath();
  ctx.rect(x, y, w, h);
  ctx.clip();
}

function vectorscope(
  ctx: CanvasRenderingContext2D,
  box: Box,
  image: HTMLCanvasElement | undefined,
  skinGuide: boolean,
  zoom: number,
) {
  const { x, y, w, h } = box,
    cx = x + w / 2,
    cy = y + h / 2,
    size = w * zoom;

  ctx.save();
  clipBox(ctx, box);
  ctx.strokeStyle = GRID;
  for (const fraction of [0.25, 0.5]) {
    ctx.beginPath();
    ctx.arc(cx, cy, size * fraction, 0, 2 * Math.PI);
    ctx.stroke();
  }
  line(ctx, [x, cy], [x + w, cy]);
  line(ctx, [cx, y], [cx, y + h]);
  if (image) ctx.drawImage(image, cx - size / 2, cy - size / 2, size, size);
  if (skinGuide) {
    const radians = (123 * Math.PI) / 180;

    ctx.setLineDash([3, 3]);
    line(
      ctx,
      [cx, cy],
      [
        cx + 0.5 * size * Math.cos(radians),
        cy - 0.5 * size * Math.sin(radians),
      ],
      "#e1b58e",
    );
    ctx.setLineDash([]);
  }
  for (const [name, [r, g, b], color] of TARGETS) {
    const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    const dx = (b - luma) / (2 * (1 - 0.0722)),
      dy = (r - luma) / (2 * (1 - 0.2126));
    const px = cx + size * dx,
      py = cy - size * dy;

    ctx.strokeStyle = color;
    ctx.strokeRect(px - 2.5, py - 2.5, 5, 5);
    label(
      ctx,
      name,
      px + Math.sign(dx) * 8,
      py - Math.sign(dy) * 6 + 3,
      "center",
      color,
    );
  }
  ctx.restore();
  label(ctx, "+Cb", x + w + 3, cy + 3, "left");
  label(ctx, "+Cr", cx, y - 3);
}

const PRIMARY_XY: [string, Vec2, string][] = [
  ["R", [0.64, 0.33], "#ed9894"],
  ["G", [0.3, 0.6], "#99cfa4"],
  ["B", [0.15, 0.06], "#99b0f0"],
];

function chromaticity(
  ctx: CanvasRenderingContext2D,
  box: Box,
  image: HTMLCanvasElement | undefined,
  ucs: boolean,
  zoom: number,
) {
  const { x, y, w, h } = box;
  const xmax = ucs ? 0.65 : 0.8,
    ymax = ucs ? 0.65 : 0.9;
  const coord = (a: number, b: number): Vec2 => {
    if (!ucs) return [a, b];
    const d = -2 * a + 12 * b + 3;

    return [(4 * a) / d, (9 * b) / d];
  };
  const [whiteX, whiteY] = coord(0.3127, 0.329);
  const toScreen = (a: number, b: number): Vec2 => [
    x + (w * (whiteX + (a - whiteX) * zoom)) / xmax,
    y + h - (h * (whiteY + (b - whiteY) * zoom)) / ymax,
  ];
  const fromXy = (a: number, b: number) => toScreen(...coord(a, b));
  const step = zoom === 1 ? 0.2 : zoom === 2 ? 0.1 : 0.05;

  for (let i = 0; i * step <= Math.max(xmax, ymax); i++) {
    const tick = i * step,
      txt = String(Number(tick.toFixed(2)));
    const [px, py] = toScreen(tick, tick);

    if (px >= x - 0.1 && px <= x + w + 0.1) {
      line(ctx, [px, y], [px, y + h]);
      label(ctx, txt, px, y + h + 12);
    }
    if (py >= y - 0.1 && py <= y + h + 0.1) {
      line(ctx, [x, py], [x + w, py]);
      label(ctx, txt, x - 4, py + 3, "right");
    }
  }

  ctx.save();
  clipBox(ctx, box);
  const [left, top] = toScreen(0, ymax);
  const primaries = PRIMARY_XY.map(([, v]) => fromXy(...v));
  const triangle = () => {
    ctx.beginPath();
    ctx.moveTo(...primaries[0]);
    ctx.lineTo(...primaries[1]);
    ctx.lineTo(...primaries[2]);
    ctx.closePath();
  };

  ctx.save();
  triangle();
  ctx.clip();
  ctx.drawImage(
    chromaticityWash(ucs ? "cie_uv" : "cie_xy"),
    left,
    top,
    w * zoom,
    h * zoom,
  );
  ctx.restore();

  ctx.beginPath();
  for (let i = 0; i < locus.length; i++) {
    const point = fromXy(locus[i][0], locus[i][1]);

    if (i) ctx.lineTo(...point);
    else ctx.moveTo(...point);
  }
  ctx.closePath();
  ctx.strokeStyle = "#838793";
  ctx.stroke();
  if (image) ctx.drawImage(image, left, top, w * zoom, h * zoom);
  // Keep the reference edge visible above the lower-resolution density bins.
  triangle();
  ctx.lineJoin = "round";
  ctx.lineWidth = 2.25;
  ctx.strokeStyle = "#35383d";
  ctx.stroke();
  ctx.lineWidth = 1;
  ctx.strokeStyle = "#b5b9bf";
  ctx.stroke();
  const [r, g] = primaries;
  const edgeX = Math.min(x + w - 23, Math.max(x + 3, (r[0] + g[0]) / 2 + 4));
  const edgeY = Math.max(y + 10, Math.min(y + h - 3, (r[1] + g[1]) / 2 - 6));

  label(ctx, "sRGB", edgeX, edgeY, "left", "#c9cbd0");
  for (let i = 0; i < primaries.length; i++) {
    const [name, , color] = PRIMARY_XY[i],
      [px, py] = primaries[i];

    label(ctx, name, px + 4, py - 4, "left", color);
  }
  const [wx, wy] = toScreen(whiteX, whiteY);

  line(ctx, [wx - 3, wy], [wx + 3, wy], "#c5c8ce");
  line(ctx, [wx, wy - 3], [wx, wy + 3], "#c5c8ce");
  label(ctx, "D65", wx + 5, wy + 9, "left", "#c9cbd0");
  ctx.restore();
  label(ctx, ucs ? "u′" : "x", x + w + 13, y + h + 10);
  label(ctx, ucs ? "v′" : "y", x - 5, y - 2, "right");
}

export function DisplayScopePlot({
  scope,
  label: name,
  mode,
  skinGuide,
  zoom,
  luma,
}: {
  scope?: DisplayScope;
  label: string;
  mode: DensityMode;
  skinGuide: boolean;
  zoom: number;
  luma: boolean;
}) {
  const images = useMemo(
    () => (scope ? densityImages(scope, mode, luma) : []),
    [scope, mode, luma],
  );
  const draw = useCallback(
    (canvas: HTMLCanvasElement) => {
      const { width: w, height: h, dpr } = resizeScopeCanvas(canvas);
      const ctx = canvas.getContext("2d");

      if (!ctx || !w || !h) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      ctx.font = "9px -apple-system, BlinkMacSystemFont, sans-serif";
      ctx.imageSmoothingEnabled = true;
      // A bilinear density raster preserves the bin centers while avoiding hard block edges.
      ctx.imageSmoothingQuality = "low";
      if (mode === "waveform" || mode === "parade")
        waveform(ctx, w, h, mode === "parade", images);
      else {
        const aspect = mode === "cie_xy" ? 8 / 9 : 1;
        const size = Math.min((w - 46) / aspect, h - 26);
        const box = {
          x: (w - size * aspect) / 2,
          y: 10,
          w: size * aspect,
          h: size,
        };

        if (mode === "vectorscope")
          vectorscope(ctx, box, images[0], skinGuide, zoom);
        else chromaticity(ctx, box, images[0], mode === "cie_uv", zoom);
      }
    },
    [images, mode, skinGuide, zoom],
  );
  const canvas = useScopeCanvas(draw);

  return <canvas ref={canvas} aria-label={name} role="img" />;
}
