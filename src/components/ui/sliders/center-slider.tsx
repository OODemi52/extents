import { useEffect, useMemo, useState } from "react";
import { Slider } from "@heroui/react";

import { SliderHeading } from "./slider-heading";

interface CenteredSliderProps {
  range: number;
  step?: number;
  label: string;
  fillColor?: string;
  trackColor?: string;
  defaultValue?: number;
  unit?: string;
  onValueChange?: (value: number) => void;
}

const TRACK_GRADIENTS: Record<string, string> = {
  "bg-linear-to-r from-blue-500 to-yellow-500":
    "linear-gradient(to right, rgb(59 130 246), rgb(234 179 8))",
  "bg-linear-to-r from-green-500 to-pink-500":
    "linear-gradient(to right, rgb(34 197 94), rgb(236 72 153))",
  "bg-linear-to-r from-zinc-700 to-zinc-500":
    "linear-gradient(to right, #48484d, #737378 50%, #bdbdc2)",
  vibrance:
    "linear-gradient(90deg, #6c6b71, #8d9099 38%, #9d9ba1 50%, #a07f90 65%, #bc9368 78%, #73a990 89%, #839ac2)",
  saturation:
    "linear-gradient(90deg, #626267, #818185 37%, #9b989c 50%, #cd7773 62%, #eaaf64 73%, #5fba8c 86%, #709af2)",
};

export function CenteredSlider({
  range = 1,
  step = 0.01,
  fillColor = "bg-white",
  trackColor,
  label,
  defaultValue = 0,
  unit,
  onValueChange,
}: CenteredSliderProps) {
  const [value, setValue] = useState(defaultValue);
  const hasCustomTrack = Boolean(trackColor);
  const trackGradient = useMemo(
    () => (trackColor ? TRACK_GRADIENTS[trackColor] : undefined),
    [trackColor],
  );
  const thumbPercent = ((value + range) / (range * 2)) * 100;
  const fillStart = Math.min(50, thumbPercent);
  const fillWidth = Math.abs(thumbPercent - 50);

  useEffect(() => {
    setValue(defaultValue);
  }, [defaultValue]);

  const changeValue = (next: number) => {
    setValue(next);
    onValueChange?.(next);
  };
  const resetValue = () => changeValue(0);

  return (
    <Slider
      aria-label={label}
      className="grid gap-0.5 pb-1"
      maxValue={range}
      minValue={-range}
      step={step}
      style={
        trackGradient
          ? ({
              "--slider-track-gradient": trackGradient,
            } as React.CSSProperties)
          : undefined
      }
      value={value}
      onChange={(nextValue) => {
        const value = Array.isArray(nextValue)
          ? (nextValue[0] ?? 0)
          : nextValue;

        changeValue(value);
      }}
      onDoubleClick={resetValue}
    >
      <SliderHeading
        label={label}
        maximum={range}
        minimum={-range}
        resetValue={0}
        step={step}
        unit={unit}
        value={value}
        onChange={changeValue}
        onReset={resetValue}
      />
      <Slider.Track className="relative h-5 w-full border-x-[0.75rem] border-x-transparent bg-transparent">
        <span
          aria-hidden="true"
          className={`pointer-events-none absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-xl ${trackGradient ? "" : (trackColor ?? "bg-zinc-700")}`}
          data-slider-ramp=""
          style={
            trackGradient
              ? { backgroundImage: "var(--slider-track-gradient)" }
              : undefined
          }
        />
        {!hasCustomTrack || !trackGradient ? (
          <span
            aria-hidden="true"
            className={`pointer-events-none absolute top-1/2 h-1 -translate-y-1/2 rounded-xl ${fillColor}`}
            style={{ left: `${fillStart}%`, width: `${fillWidth}%` }}
          />
        ) : null}
        <Slider.Thumb className="cursor-grab bg-transparent after:h-2 after:w-5 after:rounded-full after:border after:border-zinc-300/60 after:bg-zinc-400 after:shadow-md data-[dragging=true]:cursor-grabbing data-[dragging=true]:after:border-zinc-100 data-[dragging=true]:after:bg-zinc-200 data-[dragging=true]:after:ring-2 data-[dragging=true]:after:ring-white/20" />
      </Slider.Track>
    </Slider>
  );
}
