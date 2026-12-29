import type { ImageTransform, ViewportSize } from "@/types/image-transform";

import { MAX_SCALE, MIN_SCALE } from "./constants";

type Dimensions = { width: number; height: number };

export function viewportSize(
  { width, height }: Dimensions,
  ratio = 1,
): ViewportSize {
  return [Math.round(width * ratio), Math.round(height * ratio)];
}

// Resizing can move a fixed magnification beyond a limit relative to Fit.
// A step must never reverse direction or snap back to the new limit.
export function nextZoomScale(scale: number, zoomIn: boolean) {
  return zoomIn
    ? Math.max(scale, Math.min(MAX_SCALE, scale * 1.1))
    : Math.min(scale, Math.max(MIN_SCALE, scale * 0.9));
}

// The native viewer projects the same gesture for every display and pick.
// Rebase only when taking input, so a temporary clamp during layout is reversible
// but a new drag or wheel starts at the edge the photographer can actually see.
export function visibleTransform(
  transform: ImageTransform,
  size: ViewportSize,
  image: Dimensions | null,
): ImageTransform {
  const [width, height] = size;
  const [fromWidth, fromHeight] = transform.manualSize ?? size;

  if (!image?.width || !image.height) {
    return { ...transform, manualSize: transform.manualSize ?? size };
  }

  const fit = Math.min(width / image.width, height / image.height);
  const originalFit = Math.min(
    fromWidth / image.width,
    fromHeight / image.height,
  );
  const scale = transform.scale * (originalFit / fit);
  const pan = (
    offset: number,
    from: number,
    visible: number,
    pixels: number,
  ) => {
    const limit = Math.max(
      0,
      (pixels * originalFit * transform.scale - visible) / visible,
    );

    return limit > 0
      ? Math.max(-limit, Math.min(limit, offset * (from / visible)))
      : 0;
  };

  return {
    scale,
    offsetX: pan(transform.offsetX, fromWidth, width, image.width),
    offsetY: pan(transform.offsetY, fromHeight, height, image.height),
    manualSize: size,
  };
}
