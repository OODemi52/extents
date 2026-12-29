import type { DisplayScopeKind } from "@/types/inspection";
import type { GamutStage } from "../gamut/gamut-plot";

import { CaretRightIcon, ChartBarIcon } from "@phosphor-icons/react";
import { useId, useMemo, useState } from "react";

import { GamutScopePlot } from "../gamut/gamut-scope-section";

import { DisplayScopePlot } from "./display-scope-plot";

import { ClippingIndicators } from "@/features/histogram/components/clipping-indicators";
import { Histogram } from "@/features/histogram/components/histogram";
import { useLiveScope } from "@/features/inspector/hooks/use-live-scope";

const modes = {
  histogram: "Histogram",
  waveform: "Waveform",
  parade: "RGB parade",
  vectorscope: "Vectorscope",
  cie: "CIE chromaticity",
  cube: "3D RGB cube",
} as const;

export type ScopeMode = keyof typeof modes;
export type DensityMode = Exclude<DisplayScopeKind, "histogram"> | "parade";

export function ScopesPanel({
  active = true,
  collapsible = false,
}: {
  active?: boolean;
  collapsible?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();

  return (
    <section aria-label="Image scopes" className="gamut-scope scopes-panel">
      {collapsible && (
        <button
          aria-controls={id}
          aria-expanded={open}
          className="gamut-toggle"
          type="button"
          onClick={() => setOpen((value) => !value)}
        >
          <ChartBarIcon aria-hidden="true" size={15} />
          <span>Scopes</span>
          <CaretRightIcon
            aria-hidden="true"
            className="gamut-caret"
            size={12}
          />
        </button>
      )}
      <div id={id}>{active && (!collapsible || open) && <ScopeViewer />}</div>
    </section>
  );
}

const tips: Record<ScopeMode, string> = {
  histogram:
    "Final sRGB codes 0–255. Red, green, blue and BT.709 luma share a linear count scale with a smooth shoulder for dominant spikes. The tallest bin reaches the top.",
  waveform:
    "Horizontal source position, vertical sRGB code level. Additive RGB shows channel coincidence; luma is full-range BT.709 Y′.",
  parade:
    "Left-to-right image position repeated for red, green and blue. All three panels share one sRGB code and density scale.",
  vectorscope:
    "Horizontal Cb and vertical Cr in full-range BT.709. Trace hue represents chroma at a displayable brightness. Targets use 75% sRGB bars.",
  cie: "Final sRGB chromaticities, spectral locus, sRGB primaries and D65 white. Trace colors show each coordinate at a normalized brightness.",
  cube: "Signed linear sRGB. The unit cube spans black to white; exterior axes compress. Drag to orbit around its center.",
};

function ScopeViewer() {
  const [mode, setMode] = useState<ScopeMode>("histogram");
  const [coordinates, setCoordinates] = useState<"cie_xy" | "cie_uv">("cie_xy");
  const [stage, setStage] = useState<GamutStage>("adjusted");
  const [skinGuide, setSkinGuide] = useState(false);
  const [luma, setLuma] = useState(false);
  const [zoom, setZoom] = useState({ cie: 1, vectorscope: 1, cube: 1 });
  const zoomMode =
    mode === "cie" || mode === "vectorscope" || mode === "cube" ? mode : null;
  const kind =
    mode === "cie" ? coordinates : mode === "parade" ? "waveform" : mode;
  const { data, error, failed, retry, updating } = useLiveScope(kind, true);
  const display = data && "counts" in data ? data : undefined;
  const cube = data && "samples" in data ? data : undefined;
  const defined = useMemo(
    () => display?.counts.some((value) => value > 0),
    [display],
  );
  const densityMode = mode === "cie" ? coordinates : mode;
  const description = useId();

  return (
    <div className="scope-viewer" data-scope={mode}>
      <div className="scope-toolbar">
        <select
          aria-label="Scope type"
          title="Scope type"
          value={mode}
          onChange={(event) => setMode(event.target.value as ScopeMode)}
        >
          {Object.entries(modes).map(([value, name]) => (
            <option key={value} value={value}>
              {name}
            </option>
          ))}
        </select>
        <div className="scope-tools">
          {mode === "waveform" && (
            <select
              aria-label="Waveform channels"
              title="Waveform channels"
              value={luma ? "luma" : "rgb"}
              onChange={(event) => setLuma(event.target.value === "luma")}
            >
              <option value="rgb">RGB</option>
              <option value="luma">Luma</option>
            </select>
          )}
          {mode === "cie" && (
            <select
              aria-label="CIE coordinates"
              title="CIE coordinates"
              value={coordinates}
              onChange={(event) =>
                setCoordinates(event.target.value as typeof coordinates)
              }
            >
              <option value="cie_xy">1931 xy</option>
              <option value="cie_uv">1976 u′v′</option>
            </select>
          )}
          {mode === "cube" && (
            <select
              aria-label="Gamut scope stage"
              title="Sampled processing stage"
              value={stage}
              onChange={(event) => setStage(event.target.value as GamutStage)}
            >
              <option value="adjusted">Adjusted</option>
              <option value="display">Display output</option>
            </select>
          )}
          {mode === "vectorscope" && (
            <label
              className="scope-option"
              title="Conventional 123° I-line. Observed skin hue varies with the subject and the light."
            >
              <input
                aria-label="Show skin-tone guide"
                checked={skinGuide}
                type="checkbox"
                onChange={(event) => setSkinGuide(event.target.checked)}
              />
              Skin guide
            </label>
          )}
          {zoomMode && (
            <select
              aria-label="Scope zoom"
              title="Plot magnification"
              value={zoom[zoomMode]}
              onChange={(event) => {
                const value = Number(event.target.value);

                setZoom((old) => ({ ...old, [zoomMode]: value }));
              }}
            >
              {[1, 2, 4].map((value) => (
                <option key={value} value={value}>
                  {value}×
                </option>
              ))}
            </select>
          )}
        </div>
      </div>
      <div
        aria-busy={updating || (!data && !error)}
        aria-describedby={description}
        className="scope-plot"
        title={tips[mode]}
      >
        {densityMode === "cube" ? (
          <GamutScopePlot data={cube} stage={stage} zoom={zoom.cube} />
        ) : densityMode === "histogram" ? (
          <>
            <Histogram scope={display} />
            {display && <ClippingIndicators scope={display} />}
          </>
        ) : (
          <DisplayScopePlot
            label={
              mode === "cie"
                ? coordinates === "cie_xy"
                  ? "CIE 1931 xy plot"
                  : "CIE 1976 u′v′ plot"
                : modes[mode] + " plot"
            }
            luma={luma}
            mode={densityMode}
            scope={display}
            skinGuide={skinGuide}
            zoom={zoomMode ? zoom[zoomMode] : 1}
          />
        )}
        {!data && !error && (
          <span className="scope-status" role="status">
            {failed ? "Photo unavailable" : "Waiting for image…"}
          </span>
        )}
        {error && (
          <span className="scope-status" role="status" title={error}>
            Scope unavailable.{" "}
            <button type="button" onClick={retry}>
              Retry
            </button>
          </span>
        )}
        {display && !defined && (
          <span className="scope-status">
            {mode === "cie" ? "No defined chromaticities" : "No visible pixels"}
          </span>
        )}
        {data && updating && (
          <span
            aria-label="Updating scope"
            className="scope-pending"
            role="status"
            title="Updating scope"
          />
        )}
      </div>
      <p className="sr-only" id={description}>
        {tips[mode]}
      </p>
    </div>
  );
}
