import type { GamutSample, GamutScope } from "@/types/inspection";
import type { GamutPlot, GamutStage, GamutView } from "./gamut-plot";

import { ArrowCounterClockwiseIcon, CubeIcon } from "@phosphor-icons/react";
import { useCallback, useId, useMemo, useRef, useState } from "react";

import { useScopeCanvas } from "../scopes/use-scope-canvas";

import { DEFAULT_GAMUT_VIEW, drawGamutPlot, makeGamutPlot } from "./gamut-plot";
import "./gamut-scope.css";

const EMPTY: GamutSample[] = [];
const percent = new Intl.NumberFormat(undefined, {
  style: "percent",
  maximumFractionDigits: 1,
});
const number = new Intl.NumberFormat(undefined, {
  maximumSignificantDigits: 3,
});

function channel(value: number) {
  if (!Number.isFinite(value)) return "—";
  if (value !== 0 && (Math.abs(value) < 0.001 || Math.abs(value) >= 1e5))
    return value.toExponential(1);

  return number.format(value);
}

export function GamutScopePlot({
  data,
  stage,
  zoom,
}: {
  data?: GamutScope;
  stage: GamutStage;
  zoom: number;
}) {
  const [wireframe, setWireframe] = useState(true);
  const [view, setView] = useState(DEFAULT_GAMUT_VIEW);
  const samples = data?.samples ?? EMPTY;
  const plot = useMemo(() => makeGamutPlot(samples, stage), [samples, stage]);
  const count = plot.points.length;
  const help = useId();
  const fraction = (total: number) =>
    count ? percent.format(total / count) : "—";
  const stageHelp =
    stage === "display"
      ? "After the display transform, before sRGB encoding."
      : data?.processVersion === 2
        ? "V2 applies Saturation and Vibrance at display output."
        : "Before the display transform; bright pixels can exceed 1.";
  const range = `${count.toLocaleString()} samples · RGB ${channel(plot.minimum)} to ${channel(plot.maximum)}`;

  return (
    <>
      <GamutCanvas
        help={help}
        plot={plot}
        range={range}
        setView={setView}
        view={view}
        wireframe={wireframe}
        zoom={zoom}
      />
      <div className="scope-cube-tools">
        <button
          aria-label="Show cube wireframe"
          aria-pressed={wireframe}
          title="Show cube wireframe"
          type="button"
          onClick={() => setWireframe((old) => !old)}
        >
          <CubeIcon size={14} />
        </button>
        <button
          aria-label="Reset scope rotation"
          title="Reset rotation"
          type="button"
          onClick={() => setView(DEFAULT_GAMUT_VIEW)}
        >
          <ArrowCounterClockwiseIcon size={14} />
        </button>
      </div>
      {data && !count && (
        <span className="scope-status">No visible samples</span>
      )}
      <p className="sr-only" id={help}>
        Linear sRGB. {stageHelp} Axes compress outside the unit cube. Drag or
        use the arrow keys to rotate. Home resets the view.
      </p>
      <div className="scope-cube-readout">
        <span title="At least one channel below zero, outside the sRGB primaries">
          <i className="gamut-negative" />
          Outside {fraction(plot.below)}
        </span>
        <span title="At least one channel above display white">
          <i className="gamut-above" />
          Above white {fraction(plot.above)}
        </span>
        <span className="sr-only">{range}</span>
      </div>
    </>
  );
}

function GamutCanvas({
  help,
  plot,
  range,
  view,
  setView,
  wireframe,
  zoom,
}: {
  help: string;
  range: string;
  zoom: number;
  plot: GamutPlot;
  wireframe: boolean;
  view: GamutView;
  setView: React.Dispatch<React.SetStateAction<GamutView>>;
}) {
  const draw = useCallback(
    (canvas: HTMLCanvasElement) =>
      drawGamutPlot(canvas, plot, view, wireframe, zoom),
    [plot, view, wireframe, zoom],
  );
  const canvas = useScopeCanvas(draw);
  const drag = useRef<{ id: number; x: number; y: number } | null>(null);

  function rotate(yaw: number, tilt: number) {
    setView((old) => ({
      yaw: (old.yaw + yaw) % 360,
      tilt: Math.max(-80, Math.min(80, old.tilt + tilt)),
    }));
  }

  return (
    <canvas
      ref={canvas}
      aria-describedby={help}
      aria-label="3D sRGB gamut plot"
      aria-roledescription="rotatable plot"
      tabIndex={0}
      title={`Drag or use arrow keys to rotate. ${range}. Outside means a channel is below zero. Above white means a channel exceeds one.`}
      onKeyDown={(event) => {
        switch (event.key) {
          case "ArrowLeft":
            rotate(-10, 0);
            break;
          case "ArrowRight":
            rotate(10, 0);
            break;
          case "ArrowUp":
            rotate(0, 8);
            break;
          case "ArrowDown":
            rotate(0, -8);
            break;
          case "Home":
            setView(DEFAULT_GAMUT_VIEW);
            break;
          default:
            return;
        }
        event.preventDefault();
        event.stopPropagation();
      }}
      onLostPointerCapture={() => {
        drag.current = null;
      }}
      onPointerDown={(event) => {
        if (!event.isPrimary || event.button !== 0) return;
        event.currentTarget.focus();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = {
          id: event.pointerId,
          x: event.clientX,
          y: event.clientY,
        };
      }}
      onPointerMove={(event) => {
        const previous = drag.current;

        if (!previous || previous.id !== event.pointerId) return;
        rotate(
          (event.clientX - previous.x) * 0.6,
          (event.clientY - previous.y) * 0.5,
        );
        drag.current = { id: previous.id, x: event.clientX, y: event.clientY };
      }}
    />
  );
}
