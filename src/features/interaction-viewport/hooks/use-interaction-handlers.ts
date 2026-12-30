import type { RefObject } from "react";
import type {
  ImageTransform,
  ImageTransformMode,
} from "@/store/transform-store";

import { useCallback, useEffect, useRef } from "react";

import { CLICK_ZOOM_SCALE, FIT_SCALE, isFitScale } from "../constants";
import { nextZoomScale } from "../manual-transform";

import { isSelected, selectedPhoto } from "@/features/sidecar/selection";
import { useImageStore } from "@/store/image-store";
import { FIT_IMAGE_TRANSFORM } from "@/types/image-transform";

const PAN_SPEED = 1.5;
const WHEEL_COMMIT_DELAY_MS = 120;
const CLICK_MOVEMENT_THRESHOLD_PX = 4;
const DISCRETE_ZOOM_DURATION_MS = 190;

type InteractionHandlersOptions = {
  commitTransform: (mode: ImageTransformMode) => void;
  enabled: boolean;
  getTransform: () => ImageTransform;
  imagePath: string | null;
  mode: ImageTransformMode;
  setMode: (mode: ImageTransformMode) => void;
  updateTransform: (
    transform: ImageTransform,
    mode: ImageTransformMode,
  ) => void;
};

type TransformAnimationOptions = {
  anchor?: { x: number; y: number };
};

function transformsMatch(left: ImageTransform, right: ImageTransform) {
  return (
    left.scale === right.scale &&
    left.offsetX === right.offsetX &&
    left.offsetY === right.offsetY
  );
}

function isZoomedIn(transform: ImageTransform) {
  return transform.scale > FIT_SCALE && !isFitScale(transform.scale);
}

function getIdleCursor(transform: ImageTransform) {
  return isZoomedIn(transform) ? "zoom-out" : "zoom-in";
}

function normalizeWheelDelta(
  delta: number,
  deltaMode: number,
  pageSize: number,
) {
  if (deltaMode === WheelEvent.DOM_DELTA_LINE) return delta * 16;
  if (deltaMode === WheelEvent.DOM_DELTA_PAGE) return delta * pageSize;

  return delta;
}

function easeOutCubic(progress: number) {
  return 1 - Math.pow(1 - progress, 3);
}

function interpolateTransform(
  from: ImageTransform,
  to: ImageTransform,
  progress: number,
  anchor?: { x: number; y: number },
): ImageTransform {
  const scale =
    from.scale > 0 && to.scale > 0
      ? from.scale * Math.pow(to.scale / from.scale, progress)
      : from.scale + (to.scale - from.scale) * progress;

  if (anchor) {
    const scaleFactor = scale / from.scale;

    return {
      scale,
      offsetX: anchor.x + (from.offsetX - anchor.x) * scaleFactor,
      offsetY: anchor.y + (from.offsetY - anchor.y) * scaleFactor,
    };
  }

  return {
    scale,
    offsetX: from.offsetX + (to.offsetX - from.offsetX) * progress,
    offsetY: from.offsetY + (to.offsetY - from.offsetY) * progress,
  };
}

export function useInteractionHandlers(
  viewportRef: RefObject<HTMLDivElement | null>,
  {
    commitTransform,
    enabled,
    getTransform,
    imagePath,
    mode,
    setMode,
    updateTransform,
  }: InteractionHandlersOptions,
) {
  const enabledRef = useRef(enabled);
  const imagePathRef = useRef(imagePath);
  const modeRef = useRef(mode);
  const isDraggingRef = useRef(false);
  const isHoveringRef = useRef(false);
  const interactionDirtyRef = useRef(false);
  const hasDraggedRef = useRef(false);
  const activePointerIdRef = useRef<number | null>(null);
  const pointerStartRef = useRef<{ x: number; y: number } | null>(null);
  const lastPointerRef = useRef<{ x: number; y: number } | null>(null);
  const wheelCommitTimerRef = useRef<number | null>(null);
  const animationRef = useRef<{
    frame: number;
    finish: () => void;
  } | null>(null);
  const reducedMotionRef = useRef(false);

  enabledRef.current = enabled;
  imagePathRef.current = imagePath;
  modeRef.current = mode;

  const clearWheelCommitTimer = useCallback(() => {
    if (wheelCommitTimerRef.current === null) return;

    window.clearTimeout(wheelCommitTimerRef.current);
    wheelCommitTimerRef.current = null;
  }, []);

  const commitPendingTransform = useCallback(() => {
    clearWheelCommitTimer();

    if (!interactionDirtyRef.current) return;

    interactionDirtyRef.current = false;
    commitTransform("manual");
  }, [clearWheelCommitTimer, commitTransform]);

  const cancelPendingTransform = useCallback(() => {
    clearWheelCommitTimer();
    interactionDirtyRef.current = false;
  }, [clearWheelCommitTimer]);

  const applyLiveTransform = useCallback(
    (transform: ImageTransform) => {
      interactionDirtyRef.current = true;
      updateTransform(transform, modeRef.current);
    },
    [updateTransform],
  );

  const setTransformMode = useCallback(
    (nextMode: ImageTransformMode) => {
      if (modeRef.current === nextMode) return;

      modeRef.current = nextMode;
      setMode(nextMode);
    },
    [setMode],
  );

  const cancelTransformAnimation = useCallback((settle = false) => {
    const animation = animationRef.current;

    if (!animation) return;
    window.cancelAnimationFrame(animation.frame);
    animationRef.current = null;
    if (settle) animation.finish();
  }, []);

  const scheduleWheelCommit = useCallback(() => {
    clearWheelCommitTimer();

    wheelCommitTimerRef.current = window.setTimeout(() => {
      wheelCommitTimerRef.current = null;

      if (!enabledRef.current || !imagePathRef.current) return;

      commitPendingTransform();
    }, WHEEL_COMMIT_DELAY_MS);
  }, [clearWheelCommitTimer, commitPendingTransform]);

  const setCursor = useCallback(
    (cursor: string) => {
      const viewer = viewportRef.current;

      if (!viewer) return;
      viewer.style.cursor = enabledRef.current ? cursor : "";
    },
    [viewportRef],
  );

  const setGlobalCursor = useCallback((isActive: boolean) => {
    document.body.classList.toggle("cursor-grabbing", isActive);
  }, []);

  const setIdleCursor = useCallback(
    (transform = getTransform()) => {
      setCursor(getIdleCursor(transform));
    },
    [getTransform, setCursor],
  );

  const animateTransform = useCallback(
    (
      target: ImageTransform,
      targetMode: ImageTransformMode,
      options: TransformAnimationOptions = {},
    ) => {
      clearWheelCommitTimer();
      cancelTransformAnimation();
      setTransformMode(targetMode);

      const from = getTransform();

      interactionDirtyRef.current = false;
      const finish = () => {
        updateTransform({ ...target, manualSize: from.manualSize }, targetMode);
        commitTransform(targetMode);
        setIdleCursor(target);
      };

      if (transformsMatch(from, target) || reducedMotionRef.current) {
        finish();

        return;
      }

      const startedAt = performance.now();

      const tick = (timestamp: number) => {
        const linearProgress = Math.min(
          1,
          Math.max(0, (timestamp - startedAt) / DISCRETE_ZOOM_DURATION_MS),
        );

        if (linearProgress >= 1) {
          animationRef.current = null;
          finish();

          return;
        }
        const next = interpolateTransform(
          from,
          target,
          easeOutCubic(linearProgress),
          options.anchor,
        );

        updateTransform({ ...next, manualSize: from.manualSize }, targetMode);
        animation.frame = window.requestAnimationFrame(tick);
      };

      setIdleCursor(target);
      const animation = { frame: window.requestAnimationFrame(tick), finish };

      animationRef.current = animation;
    },
    [
      cancelTransformAnimation,
      clearWheelCommitTimer,
      commitTransform,
      getTransform,
      setIdleCursor,
      setTransformMode,
      updateTransform,
    ],
  );

  const resetPointerInteraction = useCallback(() => {
    const pointerId = activePointerIdRef.current;
    const viewer = viewportRef.current;

    isDraggingRef.current = false;
    hasDraggedRef.current = false;
    activePointerIdRef.current = null;
    pointerStartRef.current = null;
    lastPointerRef.current = null;
    setGlobalCursor(false);

    if (pointerId === null || !viewer?.hasPointerCapture?.(pointerId)) return;

    try {
      viewer.releasePointerCapture(pointerId);
    } catch (error) {
      console.warn(
        "[useInteractionHandlers] releasePointerCapture failed:",
        error,
      );
    }
  }, [setGlobalCursor, viewportRef]);

  const toggleClickZoom = useCallback(
    (clientX: number, clientY: number) => {
      const viewer = viewportRef.current;

      if (!viewer) return;

      const current = getTransform();
      let next: ImageTransform;

      if (modeRef.current === "fit") {
        const boundingRect = viewer.getBoundingClientRect();
        const cursorX =
          ((clientX - boundingRect.left) / boundingRect.width) * 2 - 1;
        const cursorY = -(
          ((clientY - boundingRect.top) / boundingRect.height) * 2 -
          1
        );
        const scaleFactor = CLICK_ZOOM_SCALE / current.scale;

        next = {
          scale: CLICK_ZOOM_SCALE,
          offsetX:
            current.offsetX + (1 - scaleFactor) * (cursorX - current.offsetX),
          offsetY:
            current.offsetY + (1 - scaleFactor) * (cursorY - current.offsetY),
        };

        animateTransform(next, "manual", {
          anchor: { x: cursorX, y: cursorY },
        });
      } else {
        next = { scale: FIT_SCALE, offsetX: 0, offsetY: 0 };
        animateTransform(next, "fit");
      }
    },
    [animateTransform, getTransform, viewportRef],
  );

  const handleWheel = useCallback(
    (wheelEvent: WheelEvent) => {
      if (!enabledRef.current) return;
      if (
        wheelEvent.target instanceof HTMLElement &&
        wheelEvent.target.closest('[data-filter-ui="true"]')
      ) {
        return;
      }

      const viewer = viewportRef.current;

      if (!viewer) return;

      wheelEvent.preventDefault();
      cancelTransformAnimation();
      setTransformMode("manual");

      const current = getTransform();
      let next: ImageTransform;

      if (wheelEvent.ctrlKey || wheelEvent.metaKey) {
        const boundingRect = viewer.getBoundingClientRect();
        const cursorX =
          ((wheelEvent.clientX - boundingRect.left) / boundingRect.width) * 2 -
          1;
        const cursorY = -(
          ((wheelEvent.clientY - boundingRect.top) / boundingRect.height) * 2 -
          1
        );
        const scale = nextZoomScale(current.scale, wheelEvent.deltaY <= 0);
        const scaleFactor = scale / current.scale;

        next = {
          manualSize: current.manualSize,
          scale,
          offsetX:
            current.offsetX + (1 - scaleFactor) * (cursorX - current.offsetX),
          offsetY:
            current.offsetY + (1 - scaleFactor) * (cursorY - current.offsetY),
        };
      } else {
        const deltaX = normalizeWheelDelta(
          wheelEvent.deltaX,
          wheelEvent.deltaMode,
          viewer.clientWidth || 1,
        );
        const deltaY = normalizeWheelDelta(
          wheelEvent.deltaY,
          wheelEvent.deltaMode,
          viewer.clientHeight || 1,
        );

        next = {
          ...current,
          offsetX:
            current.offsetX - (deltaX * PAN_SPEED) / (viewer.clientWidth || 1),
          offsetY:
            current.offsetY + (deltaY * PAN_SPEED) / (viewer.clientHeight || 1),
        };
      }

      applyLiveTransform(next);
      scheduleWheelCommit();
      if (!isDraggingRef.current) {
        setIdleCursor(next);
      }
    },
    [
      applyLiveTransform,
      cancelTransformAnimation,
      getTransform,
      scheduleWheelCommit,
      setIdleCursor,
      setTransformMode,
      viewportRef,
    ],
  );

  const handlePointerDown = useCallback(
    (pointerDownEvent: PointerEvent) => {
      if (!enabledRef.current) return;
      if (
        pointerDownEvent.target instanceof HTMLElement &&
        pointerDownEvent.target.closest('[data-filter-ui="true"]')
      ) {
        return;
      }
      if (pointerDownEvent.button !== 0) return;

      const viewer = viewportRef.current;

      if (!viewer) return;

      pointerDownEvent.preventDefault();
      viewer.focus({ preventScroll: true });
      clearWheelCommitTimer();

      isDraggingRef.current = true;
      hasDraggedRef.current = false;
      activePointerIdRef.current = pointerDownEvent.pointerId;
      setGlobalCursor(true);
      setCursor("grabbing");
      lastPointerRef.current = {
        x: pointerDownEvent.clientX,
        y: pointerDownEvent.clientY,
      };
      pointerStartRef.current = {
        x: pointerDownEvent.clientX,
        y: pointerDownEvent.clientY,
      };
      try {
        viewer.setPointerCapture?.(pointerDownEvent.pointerId);
      } catch (error) {
        console.warn(
          "[useInteractionHandlers] setPointerCapture failed:",
          error,
        );
      }
    },
    [clearWheelCommitTimer, setCursor, setGlobalCursor, viewportRef],
  );

  const handlePointerMove = useCallback(
    (pointerMoveEvent: PointerEvent) => {
      if (!enabledRef.current || !isDraggingRef.current) return;

      const viewer = viewportRef.current;
      const lastPointer = lastPointerRef.current;
      const pointerStart = pointerStartRef.current;

      if (!viewer || !lastPointer || !pointerStart) return;

      pointerMoveEvent.preventDefault();

      if (!hasDraggedRef.current) {
        const distanceX = pointerMoveEvent.clientX - pointerStart.x;
        const distanceY = pointerMoveEvent.clientY - pointerStart.y;

        if (
          distanceX * distanceX + distanceY * distanceY <
          CLICK_MOVEMENT_THRESHOLD_PX * CLICK_MOVEMENT_THRESHOLD_PX
        ) {
          return;
        }

        cancelTransformAnimation();
        hasDraggedRef.current = true;
        setTransformMode("manual");
      }

      const deltaX = pointerMoveEvent.clientX - lastPointer.x;
      const deltaY = pointerMoveEvent.clientY - lastPointer.y;

      lastPointerRef.current = {
        x: pointerMoveEvent.clientX,
        y: pointerMoveEvent.clientY,
      };

      const current = getTransform();

      applyLiveTransform({
        ...current,
        offsetX:
          current.offsetX + (deltaX * PAN_SPEED) / (viewer.clientWidth || 1),
        offsetY:
          current.offsetY - (deltaY * PAN_SPEED) / (viewer.clientHeight || 1),
      });
    },
    [
      applyLiveTransform,
      cancelTransformAnimation,
      getTransform,
      setTransformMode,
      viewportRef,
    ],
  );

  const handlePointerUp = useCallback(
    (pointerUpEvent: PointerEvent) => {
      if (!isDraggingRef.current) return;

      const hasDragged = hasDraggedRef.current;

      if (hasDragged) {
        commitPendingTransform();
      }

      resetPointerInteraction();

      if (hasDragged) {
        setCursor(isHoveringRef.current ? getIdleCursor(getTransform()) : "");
      } else {
        toggleClickZoom(pointerUpEvent.clientX, pointerUpEvent.clientY);
      }
    },
    [
      commitPendingTransform,
      getTransform,
      resetPointerInteraction,
      setCursor,
      toggleClickZoom,
    ],
  );

  const handlePointerCancel = useCallback(() => {
    if (!isDraggingRef.current) return;

    commitPendingTransform();
    resetPointerInteraction();
    setCursor(isHoveringRef.current ? getIdleCursor(getTransform()) : "");
  }, [
    commitPendingTransform,
    getTransform,
    resetPointerInteraction,
    setCursor,
  ]);

  const handlePointerEnter = useCallback(() => {
    isHoveringRef.current = true;
    if (isDraggingRef.current) return;
    setIdleCursor();
  }, [setIdleCursor]);

  const handlePointerLeave = useCallback(() => {
    isHoveringRef.current = false;
    if (isDraggingRef.current) return;
    setCursor("");
  }, [setCursor]);

  useEffect(() => {
    const mediaQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
    const updateReducedMotion = () => {
      reducedMotionRef.current = mediaQuery.matches;
    };

    updateReducedMotion();
    mediaQuery.addEventListener("change", updateReducedMotion);

    return () => mediaQuery.removeEventListener("change", updateReducedMotion);
  }, []);

  useEffect(() => {
    const viewer = viewportRef.current;

    if (!viewer) return;

    viewer.addEventListener("wheel", handleWheel, { passive: false });
    viewer.addEventListener("pointerdown", handlePointerDown);
    viewer.addEventListener("pointermove", handlePointerMove);
    viewer.addEventListener("pointerup", handlePointerUp);
    viewer.addEventListener("pointercancel", handlePointerCancel);
    viewer.addEventListener("pointerenter", handlePointerEnter);
    viewer.addEventListener("pointerleave", handlePointerLeave);

    return () => {
      viewer.removeEventListener("wheel", handleWheel);
      viewer.removeEventListener("pointerdown", handlePointerDown);
      viewer.removeEventListener("pointermove", handlePointerMove);
      viewer.removeEventListener("pointerup", handlePointerUp);
      viewer.removeEventListener("pointercancel", handlePointerCancel);
      viewer.removeEventListener("pointerenter", handlePointerEnter);
      viewer.removeEventListener("pointerleave", handlePointerLeave);
      resetPointerInteraction();
      viewer.style.removeProperty("cursor");
    };
  }, [
    handlePointerDown,
    handlePointerCancel,
    handlePointerEnter,
    handlePointerLeave,
    handlePointerMove,
    handlePointerUp,
    handleWheel,
    resetPointerInteraction,
    viewportRef,
  ]);

  useEffect(() => {
    if (!imagePath) return;

    // React can batch A → B → A into a single render. Invalidate the live
    // frame as soon as the selection changes, just like the stored transform.
    const unsubscribe = useImageStore.subscribe((current, previous) => {
      if (
        selectedPhoto(previous) !== imagePath ||
        selectedPhoto(current) === imagePath
      )
        return;
      if (
        !animationRef.current &&
        !interactionDirtyRef.current &&
        !isDraggingRef.current
      )
        return;

      cancelTransformAnimation();
      cancelPendingTransform();
      resetPointerInteraction();
      updateTransform(FIT_IMAGE_TRANSFORM, "fit");
    });

    // Grid and the picker take input away from the same photo. Finish the
    // requested zoom there, never a tween or the previous gesture's scale.
    // A different selection owns its own Fit and must not receive this view.
    return () => {
      unsubscribe();
      const samePhoto = isSelected(imagePath);

      cancelTransformAnimation(samePhoto);
      if (samePhoto) commitPendingTransform();
      else cancelPendingTransform();
      resetPointerInteraction();
    };
  }, [
    cancelPendingTransform,
    cancelTransformAnimation,
    commitPendingTransform,
    enabled,
    imagePath,
    resetPointerInteraction,
    updateTransform,
  ]);

  useEffect(() => {
    if (!enabled) {
      setCursor("");
    } else if (isHoveringRef.current) {
      setIdleCursor();
    }
  }, [enabled, imagePath, setCursor, setIdleCursor]);

  return { animateTransform };
}
