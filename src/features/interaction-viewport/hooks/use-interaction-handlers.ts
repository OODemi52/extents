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
  const isHoveringRef = useRef(false);
  const interactionDirtyRef = useRef(false);
  const pointerRef = useRef<{
    id: number;
    x: number;
    y: number;
    dragged: boolean;
  } | null>(null);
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

  const resetPointerInteraction = useCallback(() => {
    const pointer = pointerRef.current;

    if (!pointer) return;
    pointerRef.current = null;
    setGlobalCursor(false);

    const viewer = viewportRef.current;

    if (!viewer?.hasPointerCapture?.(pointer.id)) return;

    try {
      viewer.releasePointerCapture(pointer.id);
    } catch (error) {
      console.warn(
        "[useInteractionHandlers] releasePointerCapture failed:",
        error,
      );
    }
  }, [setGlobalCursor, viewportRef]);

  // New input takes over from the visible transform. Release the old pointer
  // with its pending work so later motion or release cannot revive that pan.
  const endInteraction = useCallback(
    (action: "cancel" | "settle") => {
      resetPointerInteraction();
      cancelTransformAnimation(action === "settle");
      if (action === "settle") commitPendingTransform();
      else cancelPendingTransform();
    },
    [
      resetPointerInteraction,
      cancelTransformAnimation,
      commitPendingTransform,
      cancelPendingTransform,
    ],
  );

  const animateTransform = useCallback(
    (
      target: ImageTransform,
      targetMode: ImageTransformMode,
      options: TransformAnimationOptions = {},
    ) => {
      endInteraction("cancel");
      setTransformMode(targetMode);

      const from = getTransform();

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
      endInteraction,
      commitTransform,
      getTransform,
      setIdleCursor,
      setTransformMode,
      updateTransform,
    ],
  );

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
      endInteraction("cancel");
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
      setIdleCursor(next);
    },
    [
      applyLiveTransform,
      endInteraction,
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
      if (pointerDownEvent.button !== 0 || pointerRef.current) return;

      const viewer = viewportRef.current;

      if (!viewer) return;

      pointerDownEvent.preventDefault();
      viewer.focus({ preventScroll: true });
      clearWheelCommitTimer();

      pointerRef.current = {
        id: pointerDownEvent.pointerId,
        x: pointerDownEvent.clientX,
        y: pointerDownEvent.clientY,
        dragged: false,
      };
      setGlobalCursor(true);
      setCursor("grabbing");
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
      const pointer = pointerRef.current;
      const viewer = viewportRef.current;

      if (!enabledRef.current || !viewer) return;
      if (!pointer || pointer.id !== pointerMoveEvent.pointerId) return;

      pointerMoveEvent.preventDefault();
      const deltaX = pointerMoveEvent.clientX - pointer.x;
      const deltaY = pointerMoveEvent.clientY - pointer.y;

      if (!pointer.dragged) {
        if (
          deltaX * deltaX + deltaY * deltaY <
          CLICK_MOVEMENT_THRESHOLD_PX * CLICK_MOVEMENT_THRESHOLD_PX
        ) {
          return;
        }

        cancelTransformAnimation();
        pointer.dragged = true;
        setTransformMode("manual");
      }

      pointer.x = pointerMoveEvent.clientX;
      pointer.y = pointerMoveEvent.clientY;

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
      const pointer = pointerRef.current;

      if (!pointer || pointer.id !== pointerUpEvent.pointerId) return;
      resetPointerInteraction();

      if (pointer.dragged) {
        commitPendingTransform();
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

  const handlePointerCancel = useCallback(
    (event: PointerEvent) => {
      const pointer = pointerRef.current;

      if (!pointer || pointer.id !== event.pointerId) return;

      commitPendingTransform();
      resetPointerInteraction();
      setCursor(isHoveringRef.current ? getIdleCursor(getTransform()) : "");
    },
    [commitPendingTransform, getTransform, resetPointerInteraction, setCursor],
  );

  const handlePointerEnter = useCallback(() => {
    isHoveringRef.current = true;
    if (pointerRef.current) return;
    setIdleCursor();
  }, [setIdleCursor]);

  const handlePointerLeave = useCallback(() => {
    isHoveringRef.current = false;
    if (pointerRef.current) return;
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
        !pointerRef.current
      )
        return;

      endInteraction("cancel");
      updateTransform(FIT_IMAGE_TRANSFORM, "fit");
    });

    // Grid and the picker take input away from the same photo. Finish the
    // requested zoom there, never a tween or the previous gesture's scale.
    // A different selection owns its own Fit and must not receive this view.
    return () => {
      unsubscribe();
      endInteraction(isSelected(imagePath) ? "settle" : "cancel");
    };
  }, [enabled, endInteraction, imagePath, updateTransform]);

  useEffect(() => {
    if (!enabled) {
      setCursor("");
    } else if (isHoveringRef.current) {
      setIdleCursor();
    }
  }, [enabled, imagePath, setCursor, setIdleCursor]);

  return { animateTransform };
}
