import type { WhiteBalance } from "@/types/sidecar";

export const WHITE_BALANCE_NAMES: Record<WhiteBalance["mode"], string> = {
  as_shot: "As Shot",
  auto: "Auto",
  daylight: "Daylight",
  cloudy: "Cloudy",
  shade: "Shade",
  tungsten: "Tungsten",
  fluorescent: "Fluorescent",
  flash: "Flash",
  custom: "Custom",
};

export const MIN_KELVIN = 2000;
export const MAX_KELVIN = 50000;
// Give common photographic temperatures room on the track. 6050 K is at 40.6%.
const kelvinSpan = 1 - Math.pow(MAX_KELVIN / MIN_KELVIN, -1 / 6);

export function kelvinToPosition(kelvin: number) {
  return (1 - Math.pow(kelvin / MIN_KELVIN, -1 / 6)) / kelvinSpan;
}

export function positionToKelvin(position: number) {
  return Math.round(MIN_KELVIN * Math.pow(1 - position * kelvinSpan, -6));
}
