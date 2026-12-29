import type {
  ImageTransform,
  ImageTransformMode,
} from "@/store/transform-store";
import type { PresentationFrame } from "@/types/commands";

import { useEffect, useRef, useCallback, useState } from "react";

import {
  developSource,
  selectRendererSource,
  showProxy,
  useRendererSource,
} from "../store/renderer-source";

import { api, type PreviewInfo } from "@/services/api";
import { FIT_IMAGE_TRANSFORM } from "@/types/image-transform";

const FULL_DECODE_DEBOUNCE_MS = 150;
const MIN_VIEWPORT_CSS_SIZE = 32;
const VIEWPORT_TRANSFORM_COMMIT_DELAY_MS = 120;

type RendererViewport = {
  x: number;
  y: number;
  width: number;
  height: number;
  frame: PresentationFrame;
};

type RendererViewportRequest = RendererViewport &
  ({ path: string; requestId: number } | { path: null; requestId: null });

function presentationTarget(path: string | null) {
  const source = useRendererSource.getState();

  if (!path || (source?.path === path && source.phase === "failed"))
    return { path: null, requestId: null };
  if (source?.path !== path || source.requestId == null) return null;

  return { path, requestId: source.requestId };
}

function transformsMatch(left: ImageTransform, right: ImageTransform) {
  return (
    left.scale === right.scale &&
    left.offsetX === right.offsetX &&
    left.offsetY === right.offsetY
  );
}

function preservePresentedTransform(
  transform: ImageTransform,
  previousViewport: RendererViewport,
  nextViewport: RendererViewport,
  imageDimensions: { width: number; height: number },
): ImageTransform {
  const previousFitScale = Math.min(
    previousViewport.width / imageDimensions.width,
    previousViewport.height / imageDimensions.height,
  );
  const nextFitScale = Math.min(
    nextViewport.width / imageDimensions.width,
    nextViewport.height / imageDimensions.height,
  );

  if (
    !Number.isFinite(previousFitScale) ||
    !Number.isFinite(nextFitScale) ||
    previousFitScale <= 0 ||
    nextFitScale <= 0
  ) {
    return transform;
  }

  return {
    scale: transform.scale * (previousFitScale / nextFitScale),
    offsetX:
      ((previousViewport.x +
        previousViewport.width / 2 +
        (transform.offsetX * previousViewport.width) / 2 -
        (nextViewport.x + nextViewport.width / 2)) *
        2) /
      nextViewport.width,
    offsetY:
      ((nextViewport.y +
        nextViewport.height / 2 -
        (previousViewport.y +
          previousViewport.height / 2 -
          (transform.offsetY * previousViewport.height) / 2)) *
        2) /
      nextViewport.height,
  };
}

function framesMatch(a: PresentationFrame, b: PresentationFrame) {
  if (a.surface[0] !== b.surface[0] || a.surface[1] !== b.surface[1])
    return false;

  const left = a.opening;
  const right = b.opening;

  if (!left || !right) return left === right;

  return (
    left.radius === right.radius &&
    left.rect.every((value, i) => value === right.rect[i])
  );
}

// The rounded opening includes the filmstrip. Measure it in the same layout
// pass as the smaller rectangle used for fitting the photo and picking.
function measureRendererViewport(
  viewportElement: HTMLDivElement | null,
  frostFrame: HTMLElement | null | undefined,
): RendererViewport | null {
  if (!viewportElement) {
    return null;
  }

  const clientViewportDimensions = viewportElement.getBoundingClientRect();

  if (
    !Number.isFinite(clientViewportDimensions.width) ||
    !Number.isFinite(clientViewportDimensions.height) ||
    clientViewportDimensions.width < MIN_VIEWPORT_CSS_SIZE ||
    clientViewportDimensions.height < MIN_VIEWPORT_CSS_SIZE
  ) {
    return null;
  }

  const devicePixelRatio = window.devicePixelRatio || 1;
  const px = (v: number) => Math.max(0, Math.round(v * devicePixelRatio));
  const frame: PresentationFrame = {
    surface: [px(window.innerWidth), px(window.innerHeight)],
    opening: null,
  };

  if (frostFrame) {
    const { left, top, right, bottom } = frostFrame.getBoundingClientRect();
    const radius =
      Number.parseFloat(getComputedStyle(frostFrame).borderTopLeftRadius) || 0;

    frame.opening = {
      rect: [px(left), px(top), px(right), px(bottom)],
      radius: px(radius),
    };
  }

  return {
    x: clientViewportDimensions.x * devicePixelRatio,
    y: clientViewportDimensions.y * devicePixelRatio,
    width: clientViewportDimensions.width * devicePixelRatio,
    height: clientViewportDimensions.height * devicePixelRatio,
    frame,
  };
}

export function useViewportSync(
  viewportRef: React.RefObject<HTMLDivElement | null>,
  frostFrame: React.RefObject<HTMLElement | null> | null,
  preview: PreviewInfo | undefined,
  thumbnailPath: string | null,
  imagePath: string | null,
  isScrubbing: boolean,
  isActive: boolean,
  scale: number,
  offsetX: number,
  offsetY: number,
  mode: ImageTransformMode,
  commitTransform: (
    transform: ImageTransform,
    mode: ImageTransformMode,
  ) => void,
) {
  const source = useRendererSource((state) =>
    isActive && state?.path === imagePath ? state : null,
  );
  const sourcePath = source?.path;
  const empty = !imagePath || source?.phase === "failed";
  const requestId = empty ? null : source?.requestId;
  const pending = source?.phase === "pending";
  const deferred = source?.deferred;
  const showingImage = Boolean(
    source?.showingProxy || source?.phase === "ready",
  );
  const imagePathRef = useRef(imagePath);

  const viewportSyncInFlightRef = useRef<RendererViewportRequest | null>(null);
  const pendingViewportRequestRef = useRef<RendererViewportRequest | null>(
    null,
  );
  const lastMeasuredViewportRef = useRef<RendererViewport | null>(null);
  const lastEmptyFrameRef = useRef<PresentationFrame | null>(null);
  const viewportTransformCommitTimerRef = useRef<number | null>(null);
  const pendingViewportTransformModeRef = useRef<ImageTransformMode | null>(
    null,
  );
  const transformFrameRef = useRef<number | null>(null);
  const pendingTransformRef = useRef<ImageTransform | null>(null);
  const lastTransformRef = useRef<
    (ImageTransform & { manual: boolean }) | null
  >(null);
  const currentTransformRef = useRef<ImageTransform>({
    scale,
    offsetX,
    offsetY,
  });
  const isActiveRef = useRef(isActive);
  const modeRef = useRef(mode);
  const commitTransformRef = useRef(commitTransform);
  const previewDimensionsRef = useRef<{
    width: number;
    height: number;
  } | null>(preview ? { width: preview.width, height: preview.height } : null);
  const showingImageRef = useRef(showingImage);
  const [isViewportReady, setIsViewportReady] = useState(false);

  isActiveRef.current = isActive;
  modeRef.current = mode;
  commitTransformRef.current = commitTransform;
  previewDimensionsRef.current = preview
    ? { width: preview.width, height: preview.height }
    : null;
  imagePathRef.current = imagePath;
  showingImageRef.current = showingImage;

  const measure = useCallback(
    () => measureRendererViewport(viewportRef.current, frostFrame?.current),
    [frostFrame, viewportRef],
  );

  const flushRendererTransform = useCallback(() => {
    transformFrameRef.current = null;

    const transform = pendingTransformRef.current;

    pendingTransformRef.current = null;

    if (!transform || !isActiveRef.current || !showingImageRef.current) return;
    // The queued viewport sends the latest transform with its own rectangle.
    if (pendingViewportRequestRef.current) return;
    const manual = modeRef.current === "manual";
    const last = lastTransformRef.current;

    if (last?.manual === manual && transformsMatch(last, transform)) return;

    lastTransformRef.current = { ...transform, manual };

    api.renderer
      .updateTransform(lastTransformRef.current)
      .catch((error) => window.reportError(error));
  }, []);

  const updateRendererTransform = useCallback(
    (transform: ImageTransform) => {
      currentTransformRef.current = transform;
      pendingTransformRef.current = transform;

      if (!isActiveRef.current || !showingImageRef.current) return;
      if (transformFrameRef.current !== null) return;

      transformFrameRef.current = window.requestAnimationFrame(
        flushRendererTransform,
      );
    },
    [flushRendererTransform],
  );

  const getRendererTransform = useCallback(
    () => currentTransformRef.current,
    [],
  );

  const flushRendererViewport = useCallback(
    function flushRendererViewportRequest() {
      const request = pendingViewportRequestRef.current;

      if (!request || !isActiveRef.current) return;
      if (viewportSyncInFlightRef.current?.requestId === request.requestId)
        return;

      pendingViewportRequestRef.current = null;
      const target = presentationTarget(imagePathRef.current);

      if (
        target?.path !== request.path ||
        target.requestId !== request.requestId
      )
        return;

      // An empty or failed canvas has no photo owner. Keep its opening on
      // the same bounded queue, and skip size-only changes in Solid.
      const last = lastEmptyFrameRef.current;

      if (
        request.path === null &&
        last &&
        ((!last.opening && !request.frame.opening) ||
          framesMatch(last, request.frame))
      )
        return;

      // A resize can wait behind a previous receipt while the user zooms or
      // resets to Fit. Read the transform at dispatch, never at enqueue time.
      const transform = {
        ...currentTransformRef.current,
        manual: modeRef.current === "manual",
      };

      viewportSyncInFlightRef.current = request;
      lastEmptyFrameRef.current = null;
      lastTransformRef.current = request.path === null ? null : transform;
      const receipt =
        request.path === null
          ? api.renderer.setFrameOpening({ frame: request.frame })
          : api.renderer.resumePresentation({ ...request, ...transform });

      void receipt
        .then((accepted) => {
          if (viewportSyncInFlightRef.current !== request) return;
          if (request.path === null) lastEmptyFrameRef.current = request.frame;
          if (accepted !== false) return;

          // The renderer was occupied. Retry once per frame, always with
          // the latest layout and transform, even if resizing has stopped.
          pendingViewportRequestRef.current ??= request;

          return new Promise<void>((resolve) =>
            window.requestAnimationFrame(() => resolve()),
          );
        })
        .catch((error) => window.reportError(error))
        .finally(() => {
          if (viewportSyncInFlightRef.current !== request) return;
          viewportSyncInFlightRef.current = null;
          flushRendererViewportRequest();
        });
    },
    [],
  );

  const queueRendererViewport = useCallback(
    (viewport: RendererViewport) => {
      const target = presentationTarget(imagePathRef.current);

      // The selection receipt will present the current rectangle once owned.
      if (!target) return;
      pendingViewportRequestRef.current = { ...viewport, ...target };
      flushRendererViewport();
    },
    [flushRendererViewport],
  );

  const commitPendingViewportTransform = useCallback(() => {
    if (viewportTransformCommitTimerRef.current !== null) {
      window.clearTimeout(viewportTransformCommitTimerRef.current);
      viewportTransformCommitTimerRef.current = null;
    }

    const pendingMode = pendingViewportTransformModeRef.current;

    pendingViewportTransformModeRef.current = null;

    if (!pendingMode || modeRef.current !== pendingMode) return;

    commitTransformRef.current(currentTransformRef.current, pendingMode);
  }, []);

  const scheduleViewportTransformCommit = useCallback(
    (transformMode: ImageTransformMode) => {
      pendingViewportTransformModeRef.current = transformMode;

      if (viewportTransformCommitTimerRef.current !== null) {
        window.clearTimeout(viewportTransformCommitTimerRef.current);
      }

      viewportTransformCommitTimerRef.current = window.setTimeout(() => {
        commitPendingViewportTransform();
      }, VIEWPORT_TRANSFORM_COMMIT_DELAY_MS);
    },
    [commitPendingViewportTransform],
  );

  const applyViewportTransform = useCallback((transform: ImageTransform) => {
    currentTransformRef.current = transform;
    pendingTransformRef.current = null;

    if (transformFrameRef.current !== null) {
      window.cancelAnimationFrame(transformFrameRef.current);
      transformFrameRef.current = null;
    }
  }, []);

  const syncRendererViewport = useCallback(() => {
    if (!isActiveRef.current) return;

    const viewport = measure();

    setIsViewportReady(viewport !== null);
    if (!viewport) return;

    const previousViewport = lastMeasuredViewportRef.current;

    if (
      previousViewport &&
      previousViewport.x === viewport.x &&
      previousViewport.y === viewport.y &&
      previousViewport.width === viewport.width &&
      previousViewport.height === viewport.height &&
      framesMatch(previousViewport.frame, viewport.frame)
    ) {
      return;
    }
    lastMeasuredViewportRef.current = viewport;

    if (presentationTarget(imagePathRef.current)?.path === null) {
      queueRendererViewport(viewport);

      return;
    }
    if (!previousViewport) return;

    const widthChanged = previousViewport.width !== viewport.width;
    const heightChanged = previousViewport.height !== viewport.height;
    const shouldPreservePresentation = modeRef.current === "manual";

    if (!shouldPreservePresentation) {
      if (
        modeRef.current === "fit" &&
        !transformsMatch(currentTransformRef.current, FIT_IMAGE_TRANSFORM)
      ) {
        applyViewportTransform(FIT_IMAGE_TRANSFORM);
        commitTransformRef.current(FIT_IMAGE_TRANSFORM, "fit");
      }

      queueRendererViewport(viewport);

      return;
    }

    const imageDimensions = previewDimensionsRef.current;
    const transform = imageDimensions
      ? preservePresentedTransform(
          currentTransformRef.current,
          previousViewport,
          viewport,
          imageDimensions,
        )
      : currentTransformRef.current;

    applyViewportTransform(transform);
    queueRendererViewport(viewport);

    if (widthChanged || heightChanged) {
      scheduleViewportTransformCommit(modeRef.current);
    }
  }, [
    applyViewportTransform,
    measure,
    queueRendererViewport,
    scheduleViewportTransformCommit,
  ]);

  useEffect(() => {
    if (isActive) return;

    setIsViewportReady(false);

    lastMeasuredViewportRef.current = null;
    lastEmptyFrameRef.current = null;
    viewportSyncInFlightRef.current = null;
    pendingViewportRequestRef.current = null;

    if (viewportTransformCommitTimerRef.current !== null) {
      commitPendingViewportTransform();
    }

    if (transformFrameRef.current !== null) {
      cancelAnimationFrame(transformFrameRef.current);
      transformFrameRef.current = null;
    }
    pendingTransformRef.current = null;
  }, [commitPendingViewportTransform, isActive]);

  useEffect(() => {
    if (!isActive || !isViewportReady) return;
    const viewport = measure();

    if (viewport && sourcePath !== imagePath) {
      // A cached selection can resolve between the panel's ResizeObserver
      // delivery and its next frame. Resume from the new owner's measurement.
      lastMeasuredViewportRef.current = viewport;
      selectRendererSource(imagePath, viewport, isScrubbing);
    }
  }, [isActive, isViewportReady, measure, imagePath, sourcePath, isScrubbing]);

  useEffect(() => {
    if (!isActive || !isViewportReady || (!empty && requestId == null)) return;
    const viewport = lastMeasuredViewportRef.current;

    if (viewport) queueRendererViewport(viewport);
  }, [isActive, isViewportReady, empty, requestId, queueRendererViewport]);

  useEffect(() => {
    const proxyPath = preview?.path ?? thumbnailPath;

    if (isViewportReady && requestId != null && proxyPath)
      showProxy(requestId, proxyPath);
  }, [isViewportReady, requestId, preview?.path, thumbnailPath]);

  // A delayed selection receipt must also wake the full decode after scrubbing.
  useEffect(() => {
    if (!pending || !isViewportReady || requestId == null || isScrubbing)
      return;
    if (!deferred) {
      developSource(requestId);

      return;
    }
    const timer = window.setTimeout(
      () => developSource(requestId),
      FULL_DECODE_DEBOUNCE_MS,
    );

    return () => window.clearTimeout(timer);
  }, [pending, deferred, isViewportReady, requestId, isScrubbing]);

  // Resize Listeners
  useEffect(() => {
    if (!isActive) return;

    const viewportElement = viewportRef.current;

    if (!viewportElement) return;

    // A ResizeObserver runs before WebKit submits the changed panel layout.
    // Sample it at the next animation frame so Metal doesn't present that
    // layout ahead of the panel. Window resizing has its own native clock.
    let panelFrame: number | null = null;
    const resizeObserver = new ResizeObserver(() => {
      if (panelFrame !== null) return;
      panelFrame = requestAnimationFrame(() => {
        panelFrame = null;
        syncRendererViewport();
      });
    });

    resizeObserver.observe(viewportElement);
    if (frostFrame?.current) resizeObserver.observe(frostFrame.current);
    window.addEventListener("resize", syncRendererViewport);
    // Initial loading can start in a hidden window. When restoring an existing
    // photo, wait for layout so Grid's panel sizes never become the zoom anchor.
    if (!useRendererSource.getState() || lastMeasuredViewportRef.current)
      syncRendererViewport();

    return () => {
      resizeObserver.disconnect();
      if (panelFrame !== null) cancelAnimationFrame(panelFrame);
      window.removeEventListener("resize", syncRendererViewport);
      if (viewportTransformCommitTimerRef.current !== null) {
        commitPendingViewportTransform();
      }
    };
  }, [
    commitPendingViewportTransform,
    frostFrame,
    syncRendererViewport,
    viewportRef,
    isActive,
  ]);

  // Keep durable transform changes and direct manipulation on the same pipeline.
  useEffect(() => {
    updateRendererTransform({ scale, offsetX, offsetY });
  }, [offsetX, offsetY, scale, updateRendererTransform]);

  useEffect(() => {
    if (!isActive || !showingImage) return;

    updateRendererTransform(currentTransformRef.current);
  }, [isActive, mode, showingImage, updateRendererTransform]);

  useEffect(
    () => () => {
      viewportSyncInFlightRef.current = null;
      pendingViewportRequestRef.current = null;
      if (transformFrameRef.current !== null) {
        cancelAnimationFrame(transformFrameRef.current);
      }
    },
    [],
  );

  return {
    source,
    getTransform: getRendererTransform,
    updateTransform: updateRendererTransform,
  };
}
