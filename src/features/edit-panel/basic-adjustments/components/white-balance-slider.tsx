import {
  kelvinToPosition,
  positionToKelvin,
  MIN_KELVIN,
  MAX_KELVIN,
} from "../white-balance";

import { SliderHeading } from "@/components/ui/sliders/slider-heading";
import "./white-balance-slider.css";

type WhiteBalanceSliderProps = {
  axis: "temperature" | "tint";
  value?: number;
  resetValue?: number;
  onChange: (value: number) => void;
};

export function WhiteBalanceSlider({
  axis,
  value,
  resetValue,
  onChange,
}: WhiteBalanceSliderProps) {
  const temperature = axis === "temperature";
  const label = temperature ? "Temperature" : "Tint";
  const minimum = temperature ? MIN_KELVIN : -150;
  const maximum = temperature ? MAX_KELVIN : 150;
  const disabled = value === undefined || resetValue === undefined;
  const reset = () => {
    if (resetValue !== undefined) onChange(resetValue);
  };

  return (
    <div className="grid gap-0.5 pb-1">
      <SliderHeading
        disabled={disabled}
        label={label}
        maximum={maximum}
        minimum={minimum}
        resetValue={resetValue ?? minimum}
        step={1}
        unit={temperature ? "K" : undefined}
        value={value ?? minimum}
        onChange={onChange}
        onReset={reset}
      />
      <input
        aria-label={label}
        aria-valuetext={
          value === undefined
            ? undefined
            : `${Math.round(value)}${temperature ? " K" : ""}`
        }
        className={`white-balance-slider ${axis} editor-focus-ring`}
        disabled={disabled}
        max={temperature ? 1000 : maximum}
        min={temperature ? 0 : minimum}
        step={1}
        type="range"
        value={
          temperature
            ? Math.round(1000 * kelvinToPosition(value ?? minimum))
            : Math.round(value ?? 0)
        }
        onChange={(event) => {
          const tick = event.currentTarget.valueAsNumber;

          onChange(temperature ? positionToKelvin(tick / 1000) : tick);
        }}
        onDoubleClick={reset}
      />
    </div>
  );
}
