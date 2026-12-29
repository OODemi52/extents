import type { DisplayScope } from "@/types/inspection";

import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";

import {
  createHistogramRenderer,
  HISTOGRAM_STROKE_WIDTH,
  HISTOGRAM_TRACES,
} from "./histogram-webgl";

import {
  resizeScopeCanvas,
  useScopeCanvas,
} from "@/features/inspector/components/scopes/use-scope-canvas";

type ChartProps = { bins: Float32Array };

function histogramBins(scope: DisplayScope | undefined) {
  const width = scope?.binWidth ?? 256;
  const bins = new Float32Array(width * 4);

  if (!scope) return bins;
  const occupied: number[] = [];

  for (let i = 0; i < width; i++) {
    for (let c = 0; c < 4; c++) bins[4 * i + c] = scope.counts[c * width + i];
    const highest = Math.max(
      bins[4 * i],
      bins[4 * i + 1],
      bins[4 * i + 2],
      bins[4 * i + 3],
    );

    if (highest > 0) occupied.push(highest);
  }
  if (!occupied.length) return bins;
  occupied.sort((a, b) => a - b);
  const peak = occupied[occupied.length - 1];
  const knee = 1.5 * occupied[Math.floor(0.95 * (occupied.length - 1))];
  // Ordinary counts stay proportional. A dominant spike has a continuous
  // shoulder with unit slope at the knee, shared by all channels and scale invariant.
  const shoulder = (count: number) => {
    const extra = Math.max(0, count - knee);

    return Math.min(count, knee) + extra / (1 + extra / (0.35 * knee));
  };
  const scale = shoulder(peak);

  for (let i = 0; i < bins.length; i++) bins[i] = shoulder(bins[i]) / scale;

  return bins;
}

function HistogramGPU({
  bins,
  fallback,
}: ChartProps & { fallback: () => void }) {
  const renderer = useRef<ReturnType<typeof createHistogramRenderer>>(null);
  const draw = useCallback(
    (canvas: HTMLCanvasElement) => {
      const { dpr } = resizeScopeCanvas(canvas);

      renderer.current?.draw(bins, dpr);
    },
    [bins],
  );
  const canvas = useScopeCanvas(draw);

  useLayoutEffect(() => {
    const element = canvas.current;

    if (!element) return;
    const instance = createHistogramRenderer(element);

    if (!instance) {
      fallback();

      return;
    }
    renderer.current = instance;
    element.addEventListener("webglcontextlost", fallback);

    return () => {
      element.removeEventListener("webglcontextlost", fallback);
      renderer.current = null;
      instance.dispose();
    };
  }, [canvas, fallback]);

  return (
    <canvas
      ref={canvas}
      aria-label="Final output RGB and luma histogram"
      data-renderer="webgl2"
      role="img"
    />
  );
}

function Histogram2D({ bins }: ChartProps) {
  const draw = useCallback(
    (canvas: HTMLCanvasElement) => {
      const { dpr, width, height } = resizeScopeCanvas(canvas);
      const ctx = canvas.getContext("2d");

      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.fillStyle = "#17181b";
      ctx.fillRect(0, 0, width, height);
      const x = 3,
        bottom = height - 3,
        w = width - 6,
        h = height - 6;

      if (w <= 0 || h <= 0) return;
      const count = bins.length / 4;

      ctx.save();
      ctx.setTransform(dpr * w, 0, 0, -dpr * h, dpr * x, dpr * bottom);
      ctx.beginPath();
      ctx.rect(0, 0, 1, 1);
      ctx.clip();
      ctx.lineWidth = HISTOGRAM_STROKE_WIDTH;
      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      for (const { channel, fill, stroke } of HISTOGRAM_TRACES) {
        const curve = new Path2D();

        curve.moveTo(0, bins[channel]);
        for (let i = 1; i < count; i++)
          curve.lineTo(i / (count - 1), bins[4 * i + channel]);
        const area = new Path2D(curve);

        area.lineTo(1, 0);
        area.lineTo(0, 0);
        area.closePath();
        ctx.fillStyle = `rgba(${fill.join(",")})`;
        ctx.fill(area);
        ctx.strokeStyle = `rgba(${stroke.join(",")})`;
        ctx.stroke(curve);
      }
      ctx.restore();
    },
    [bins],
  );
  const canvas = useScopeCanvas(draw);

  return (
    <canvas
      ref={canvas}
      aria-label="Final output RGB and luma histogram"
      data-renderer="canvas2d"
      role="img"
    />
  );
}

export function Histogram({ scope }: { scope?: DisplayScope }) {
  const [useFallback, setFallback] = useState(false);
  const fallback = useCallback(() => setFallback(true), []);
  const bins = useMemo(() => histogramBins(scope), [scope]);

  return useFallback ? (
    <Histogram2D bins={bins} />
  ) : (
    <HistogramGPU bins={bins} fallback={fallback} />
  );
}
