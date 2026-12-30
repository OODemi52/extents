import type {
  ImageTransform,
  ImageTransformMode,
} from "@/store/transform-store";
import type { CommandArgs, PresentationFrame } from "@/types/commands";

import { useEffect, useRef, useCallback, useState } from "react";

import { viewportSize, visibleTransform } from "../manual-transform";
import {
  developSource,
  selectRendererSource,
  showProxy,
  useRendererSource,
} from "../store/renderer-source";

import { api, type PreviewInfo } from "@/services/api";
import { useImageTransformStore } from "@/store/transform-store";
import { FIT_IMAGE_TRANSFORM } from "@/types/image-transform";

const FULL_DECODE_DEBOUNCE_MS = 150;
const MIN_VIEWPORT_CSS_SIZE = 32;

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

type RendererTransform = CommandArgs["update_transform"];

function transformsMatch(left: RendererTransform, right: RendererTransform) {
  return (
    left.scale === right.scale &&
    left.offsetX === right.offsetX &&
    left.offsetY === right.offsetY &&
    left.manualSize?.[0] === right.manualSize?.[0] &&
    left.manualSize?.[1] === right.manualSize?.[1]
  );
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
  { scale, offsetX, offsetY, manualSize }: ImageTransform,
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
  const transformFrameRef = useRef<number | null>(null);
  const lastTransformRef = useRef<RendererTransform | null>(null);
  const currentTransformRef = useRef<ImageTransform>({
    scale,
    offsetX,
    offsetY,
    manualSize,
  });
  const isActiveRef = useRef(isActive);
  const image = source?.dimensions
    ? { width: source.dimensions[0], height: source.dimensions[1] }
    : (preview ?? null);
  const dimensionsRef = useRef(image);
  const showingImageRef = useRef(showingImage);
  const [isViewportReady, setIsViewportReady] = useState(false);

  isActiveRef.current = isActive;
  // A departing view can still settle its last gesture during effect cleanup.
  if (isActive) dimensionsRef.current = image;
  imagePathRef.current = imagePath;
  showingImageRef.current = showingImage;

  const measure = useCallback(
    () => measureRendererViewport(viewportRef.current, frostFrame?.current),
    [frostFrame, viewportRef],
  );

  const rendererTransform = useCallback((): RendererTransform => {
    const transform = currentTransformRef.current;

    return { ...transform, manualSize: transform.manualSize ?? null };
  }, []);

  const flushRendererTransform = useCallback(() => {
    transformFrameRef.current = null;
    if (!isActiveRef.current || !showingImageRef.current) return;
    // The queued viewport sends the latest transform with its own rectangle.
    if (pendingViewportRequestRef.current) return;
    const transform = rendererTransform();
    const last = lastTransformRef.current;

    if (last && transformsMatch(last, transform)) return;

    lastTransformRef.current = transform;
    api.renderer
      .updateTransform(transform)
      .catch((error) => window.reportError(error));
  }, [rendererTransform]);

  const stageTransform = useCallback(
    (transform: ImageTransform) => {
      currentTransformRef.current = transform;
      if (!isActiveRef.current || !showingImageRef.current) return;
      if (transformFrameRef.current !== null) return;
      transformFrameRef.current = window.requestAnimationFrame(
        flushRendererTransform,
      );
    },
    [flushRendererTransform],
  );

  const getRendererTransform = useCallback(() => {
    const current = currentTransformRef.current;
    // Input can precede the next ResizeObserver presentation. Use the same
    // live rectangle as the pointer, without advancing the presentation queue.
    const rect = viewportRef.current?.getBoundingClientRect();

    if (
      !rect ||
      rect.width < MIN_VIEWPORT_CSS_SIZE ||
      rect.height < MIN_VIEWPORT_CSS_SIZE
    )
      return current;

    const size = viewportSize(rect, window.devicePixelRatio || 1);

    return current.manualSize
      ? visibleTransform(current, size, dimensionsRef.current)
      : { ...current, manualSize: size };
  }, [viewportRef]);

  // Checkpoints need the same projected scale and pan as input. Read them
  // on demand instead of publishing a store change per frame of a resize.
  useEffect(() => {
    if (!isActive) return;
    useImageTransformStore.setState({ readVisible: getRendererTransform });

    return () => {
      if (
        useImageTransformStore.getState().readVisible === getRendererTransform
      )
        useImageTransformStore.setState({ readVisible: undefined });
    };
  }, [getRendererTransform, isActive]);

  const updateRendererTransform = useCallback(
    (transform: ImageTransform, transformMode: ImageTransformMode) => {
      const viewport = lastMeasuredViewportRef.current;

      // On return from Grid the gesture can measure Detail before the
      // first presentation. Only fall back to a queued size if needed.
      const size = transform.manualSize ?? (viewport && viewportSize(viewport));

      stageTransform(
        transformMode === "manual" && size
          ? visibleTransform(transform, size, dimensionsRef.current)
          : { ...transform, manualSize: undefined },
      );
    },
    [stageTransform],
  );

  const commitRendererTransform = useCallback(
    (transformMode: ImageTransformMode) => {
      commitTransform(currentTransformRef.current, transformMode);
    },
    [commitTransform],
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
      const transform = rendererTransform();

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
    [rendererTransform],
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

    if (
      previousViewport ||
      presentationTarget(imagePathRef.current)?.path === null
    ) {
      queueRendererViewport(viewport);
    }
  }, [measure, queueRendererViewport]);

  useEffect(() => {
    if (isActive) return;

    setIsViewportReady(false);

    lastMeasuredViewportRef.current = null;
    lastEmptyFrameRef.current = null;
    viewportSyncInFlightRef.current = null;
    pendingViewportRequestRef.current = null;

    if (transformFrameRef.current !== null) {
      cancelAnimationFrame(transformFrameRef.current);
      transformFrameRef.current = null;
    }
  }, [isActive]);

  useEffect(() => {
    if (!isActive || !isViewportReady) return;
    const viewport = measure();

    if (viewport && sourcePath !== imagePath) {
      // A cached selection can resolve between the panel's ResizeObserver
      // delivery and its next frame. Resume from the new owner's measurement.
      lastMeasuredViewportRef.current = viewport;
      // Uncommitted wheel or animation steps belong to the previous photo.
      // The store may already be at Fit and never trigger another reset.
      currentTransformRef.current = FIT_IMAGE_TRANSFORM;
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
    };
  }, [frostFrame, syncRendererViewport, viewportRef, isActive]);

  // Durable changes include resets and returning from Grid. Don't rebase a
  // stored gesture just because its viewport is now a different size.
  useEffect(() => {
    stageTransform({ scale, offsetX, offsetY, manualSize });
  }, [offsetX, offsetY, scale, manualSize, stageTransform]);

  useEffect(() => {
    if (!isActive || !showingImage) return;
    const transform = currentTransformRef.current;
    const viewport = lastMeasuredViewportRef.current;

    if (mode === "manual" && !transform.manualSize && viewport) {
      stageTransform({ ...transform, manualSize: viewportSize(viewport) });
    } else {
      stageTransform(transform);
    }
  }, [isActive, mode, showingImage, stageTransform]);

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
    commitTransform: commitRendererTransform,
  };
}
