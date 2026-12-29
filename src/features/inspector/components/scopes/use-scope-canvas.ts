import { useCallback, useEffect, useLayoutEffect, useRef } from "react";

export function resizeScopeCanvas(canvas: HTMLCanvasElement) {
  const width = canvas.clientWidth,
    height = canvas.clientHeight;
  const dpr = window.devicePixelRatio || 1;
  const backingWidth = Math.round(width * dpr),
    backingHeight = Math.round(height * dpr);

  if (canvas.width !== backingWidth) canvas.width = backingWidth;
  if (canvas.height !== backingHeight) canvas.height = backingHeight;

  return { width, height, dpr };
}

// Schedule one paint per data, control or size change. An idle scope schedules no frames.
export function useScopeCanvas(paint: (element: HTMLCanvasElement) => void) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const render = useRef(paint);
  const frame = useRef(0);
  const schedule = useCallback(() => {
    if (frame.current) return;
    frame.current = window.requestAnimationFrame(() => {
      frame.current = 0;
      if (canvas.current) render.current(canvas.current);
    });
  }, []);

  useLayoutEffect(() => {
    render.current = paint;
    schedule();
  }, [paint, schedule]);
  useEffect(() => {
    const element = canvas.current;

    if (!element) return;
    const observer = new ResizeObserver(schedule);

    observer.observe(element);
    window.addEventListener("resize", schedule);

    return () => {
      observer.disconnect();
      window.removeEventListener("resize", schedule);
      window.cancelAnimationFrame(frame.current);
      frame.current = 0;
    };
  }, [schedule]);

  return canvas;
}
