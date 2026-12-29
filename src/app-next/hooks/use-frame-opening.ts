import type { CommandArgs } from "@/types/commands";

import { useLayoutEffect, useRef } from "react";

import { api } from "@/services/api";

type Bounds = CommandArgs["set_frame_opening"]["bounds"];

// Avoid queueing an entire resize gesture behind a busy GPU.
function frameUpdates() {
  let running = false;
  let next: Bounds | undefined;
  let last: Bounds | undefined;

  return async (bounds: Bounds) => {
    next = bounds;
    if (running) return;
    running = true;
    try {
      while (next !== undefined) {
        const current: Bounds = next;

        next = undefined;
        if (
          last === current ||
          (last &&
            current &&
            current.radius === last.radius &&
            current.rect.every((v, i) => v === last?.rect[i]))
        )
          continue;
        try {
          await api.renderer.setFrameOpening({ bounds: current });
          last = current;
        } catch (error) {
          window.reportError(error);
        }
      }
    } finally {
      running = false;
    }
  };
}

// Measure the full opening, including the filmstrip. The smaller fitting
// viewport still determines the photo's initial zoom and eyedropper area.
export function useFrameOpening(frosted: boolean) {
  const main = useRef<HTMLElement>(null);
  const updates = useRef<ReturnType<typeof frameUpdates> | null>(null);

  useLayoutEffect(() => {
    const node = main.current;

    if (!node) return;
    const send = (updates.current ??= frameUpdates());

    if (!frosted) {
      void send(null);

      return;
    }
    const measure = () => {
      const { left, top, right, bottom } = node.getBoundingClientRect();
      const px = (v: number) =>
        Math.max(0, Math.round(v * window.devicePixelRatio));
      const radius =
        Number.parseFloat(getComputedStyle(node).borderTopLeftRadius) || 0;

      void send({
        rect: [px(left), px(top), px(right), px(bottom)],
        radius: px(radius),
      });
    };
    const observer = new ResizeObserver(measure);

    measure();
    observer.observe(node);
    window.addEventListener("resize", measure);

    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [frosted]);

  return main;
}
