import type { RefObject } from "react";
import type { FileMetadata } from "@/types/image";

import {
  forwardRef,
  memo,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";

import { includeActiveOption } from "../active-option";

import { GridItem } from "./grid-item";

import { useWorkspaceWidthTransitionSubscription } from "@/components/ui/workspace-width-transition";

const GRID_ITEM_SIZE = 140;
const GAP = 8;
const OVERSCAN_ROWS = 4;
const PREFETCH_ROW_BUFFER = 6;
const PANEL_REFLOW_DURATION_MS = 250;
const DIRECT_REFLOW_DURATION_MS = 180;
const REFLOW_EASING = "cubic-bezier(0.25, 0.8, 0.25, 1)";
const RECENT_PANEL_TRANSITION_MS = 100;

type GridGeometry = {
  cellSize: number;
  columns: number;
  rowCount: number;
  rowStride: number;
  totalHeight: number;
  width: number;
};

type Viewport = {
  height: number;
  scrollTop: number;
  width: number;
};

type ViewportSize = Pick<Viewport, "width" | "height">;

type LayoutSnapshot = {
  endIndex: number;
  files: FileMetadata[];
  geometry: GridGeometry;
  scrollTop: number;
  startIndex: number;
};

export type VirtualGridHandle = {
  getColumns: () => number;
  scrollToIndex: (index: number, align?: "auto" | "center") => void;
};

type VirtualGridProps = {
  active: boolean;
  files: FileMetadata[];
  onSelect: (path: string, selectionMode?: "single" | "multi") => void;
  prefetchThumbnails: (paths: string[]) => void;
  scrollElementRef: RefObject<HTMLDivElement | null>;
  selectedIndex: number;
  selectedPaths: Set<string>;
  showFileExtensionInGrid: boolean;
  showFileNameInGrid: boolean;
};

const EMPTY_VIEWPORT: Viewport = {
  height: 0,
  scrollTop: 0,
  width: 0,
};

function getColumnCount(width: number) {
  return Math.max(1, Math.floor((width + GAP) / (GRID_ITEM_SIZE + GAP)));
}

function getGridGeometry(width: number, itemCount: number): GridGeometry {
  if (width < 1) {
    return {
      cellSize: GRID_ITEM_SIZE,
      columns: 1,
      rowCount: itemCount,
      rowStride: GRID_ITEM_SIZE + GAP,
      totalHeight: 0,
      width: 0,
    };
  }

  const columns = getColumnCount(width);
  const cellSize = GRID_ITEM_SIZE;
  const rowCount = Math.ceil(itemCount / columns);
  const rowStride = cellSize + GAP;
  const totalHeight = rowCount > 0 ? rowCount * rowStride - GAP : 0;

  return {
    cellSize,
    columns,
    rowCount,
    rowStride,
    totalHeight,
    width,
  };
}

function getItemPosition(
  index: number,
  geometry: GridGeometry,
  layoutWidth = geometry.width,
) {
  const column = index % geometry.columns;
  const row = Math.floor(index / geometry.columns);
  const columnProgress =
    geometry.columns > 1 ? column / (geometry.columns - 1) : 0;

  return {
    x: Math.max(0, layoutWidth - geometry.rowStride) * columnProgress,
    y: row * geometry.rowStride,
  };
}

function getItemLeft(index: number, geometry: GridGeometry) {
  const column = index % geometry.columns;

  if (geometry.columns === 1) return "0px";

  const columnProgress = column / (geometry.columns - 1);

  return `calc(${columnProgress * 100}% - ${columnProgress * geometry.rowStride}px)`;
}

function getItemTransform(x: number, y: number) {
  return `translate3d(${x}px, ${y}px, 0)`;
}

function getItemBaseTransform(index: number, geometry: GridGeometry) {
  const { y } = getItemPosition(index, geometry);

  return getItemTransform(0, y);
}

function getContentRect(element: HTMLDivElement) {
  const styles = window.getComputedStyle(element);
  const horizontalPadding =
    Number.parseFloat(styles.paddingLeft) +
    Number.parseFloat(styles.paddingRight);
  const verticalPadding =
    Number.parseFloat(styles.paddingTop) +
    Number.parseFloat(styles.paddingBottom);

  return {
    height: Math.max(0, element.clientHeight - verticalPadding),
    width: Math.max(0, element.clientWidth - horizontalPadding),
  };
}

function clampScrollTop(
  scrollTop: number,
  geometry: GridGeometry,
  viewportHeight: number,
) {
  return Math.min(
    Math.max(0, scrollTop),
    Math.max(0, geometry.totalHeight - viewportHeight),
  );
}

export const VirtualGrid = memo(
  forwardRef<VirtualGridHandle, VirtualGridProps>(function VirtualGrid(
    {
      active,
      files,
      onSelect,
      prefetchThumbnails,
      scrollElementRef,
      selectedIndex,
      selectedPaths,
      showFileExtensionInGrid,
      showFileNameInGrid,
    },
    ref,
  ) {
    const surfaceRef = useRef<HTMLDivElement>(null);
    const frameRef = useRef(0);
    const pendingScrollAdjustmentRef = useRef<{
      scrollTop: number;
      rowDelta: number;
    } | null>(null);
    const viewportRef = useRef(EMPTY_VIEWPORT);
    const geometryRef = useRef(getGridGeometry(0, files.length));
    const itemCountRef = useRef(files.length);
    const selectedIndexRef = useRef(selectedIndex);
    const layoutSnapshotRef = useRef<LayoutSnapshot | null>(null);
    const animationsRef = useRef(new Map<string, Animation>());
    const reducedMotionRef = useRef(false);
    const panelTransitionRef = useRef({ active: false, completedAt: 0 });
    const [viewport, setViewport] = useState(EMPTY_VIEWPORT);

    itemCountRef.current = files.length;
    selectedIndexRef.current = selectedIndex;

    const geometry = useMemo(
      () => getGridGeometry(viewport.width, files.length),
      [files.length, viewport.width],
    );

    const handlePanelTransition = useCallback(
      (transitionActive: boolean) => {
        if (!active) {
          panelTransitionRef.current = { active: false, completedAt: 0 };

          return;
        }

        panelTransitionRef.current.active = transitionActive;

        if (!transitionActive) {
          panelTransitionRef.current.completedAt = performance.now();
        }
      },
      [active],
    );

    useWorkspaceWidthTransitionSubscription(handlePanelTransition);

    const commitViewport = useCallback(
      (size: ViewportSize) => {
        frameRef.current = 0;

        if (!active) return;

        const element = scrollElementRef.current;

        if (!element) return;

        const previousViewport = viewportRef.current;
        const previousGeometry = geometryRef.current;
        const width = Math.round(size.width);
        const height = Math.round(size.height);
        const nextGeometry = getGridGeometry(width, itemCountRef.current);
        let scrollTop = element.scrollTop;

        if (
          previousGeometry.width > 0 &&
          (width !== previousGeometry.width ||
            height !== previousViewport.height) &&
          itemCountRef.current > 0
        ) {
          const selected = selectedIndexRef.current;
          // The browser may have scrolled for a key press or wheel event
          // after the last React commit, before the queued scroll frame.
          const top = scrollTop;
          const rowTop = (index: number, layout: GridGeometry) =>
            Math.floor(index / layout.columns) * layout.rowStride;
          const selectedTop = rowTop(selected, previousGeometry);

          // Keep a visible selection in view as rows wrap. If the user scrolled
          // away from it, anchor the first visible row at its previous offset.
          // On expansion the browser can already have clamped scrollTop to
          // the bottom of the taller viewport, still with the old columns.
          const clampedAtBottom =
            height > previousViewport.height &&
            Math.abs(top - (element.scrollHeight - element.clientHeight)) < 1;
          // During a reversal WebKit can clamp at an intermediate height
          // before delivering resize. Keep a previously pinned last row
          // while it still intersects the viewport, even short of the new end.
          const selectedBottom = selectedTop + previousGeometry.cellSize;
          const pinnedLastRow =
            selectedBottom === previousGeometry.totalHeight &&
            previousViewport.scrollTop + previousViewport.height >=
              selectedBottom &&
            selectedTop < top + previousViewport.height;
          const keepSelection =
            selected >= 0 &&
            selectedTop >= top &&
            (pinnedLastRow ||
              selectedBottom <=
                top + (clampedAtBottom ? height : previousViewport.height));
          const anchor = keepSelection
            ? selected
            : Math.floor(top / previousGeometry.rowStride) *
              previousGeometry.columns;
          const offset = Math.min(
            rowTop(anchor, previousGeometry) - top,
            Math.max(0, height - nextGeometry.cellSize),
          );

          scrollTop = clampScrollTop(
            rowTop(anchor, nextGeometry) - offset,
            nextGeometry,
            height,
          );
          // A shorter window can force the anchor upward. Rebase the whole
          // moving row at that clamped position, including interrupted reflows.
          pendingScrollAdjustmentRef.current = {
            scrollTop,
            rowDelta:
              rowTop(anchor, nextGeometry) - rowTop(anchor, previousGeometry),
          };
        }

        const nextViewport = { height, scrollTop, width };

        if (
          Math.abs(nextViewport.width - previousViewport.width) < 1 &&
          Math.abs(nextViewport.height - previousViewport.height) < 1 &&
          Math.abs(nextViewport.scrollTop - previousViewport.scrollTop) < 0.5
        ) {
          return;
        }

        viewportRef.current = nextViewport;
        geometryRef.current = nextGeometry;
        setViewport(nextViewport);
      },
      [active, scrollElementRef],
    );

    useLayoutEffect(() => {
      if (!active) return;

      const element = scrollElementRef.current;

      if (!element) return;

      commitViewport(getContentRect(element));

      const handleScroll = () => {
        if (frameRef.current) return;

        frameRef.current = window.requestAnimationFrame(() =>
          commitViewport(viewportRef.current),
        );
      };
      const resize = ({ width, height }: ViewportSize) => {
        if (
          Math.round(height) === viewportRef.current.height &&
          getColumnCount(Math.round(width)) === geometryRef.current.columns
        )
          return;

        // A resize must re-anchor the selected row before this frame paints.
        // Only scrolling can wait for the next animation frame.
        window.cancelAnimationFrame(frameRef.current);
        flushSync(() => commitViewport({ width, height }));
      };
      const handleWindowResize = () => resize(getContentRect(element));
      const observer = new ResizeObserver(([entry]) => {
        if (entry) resize(entry.contentRect);
      });

      window.addEventListener("resize", handleWindowResize);
      element.addEventListener("scroll", handleScroll, { passive: true });
      observer.observe(element);

      return () => {
        window.removeEventListener("resize", handleWindowResize);
        element.removeEventListener("scroll", handleScroll);
        observer.disconnect();

        if (frameRef.current) {
          window.cancelAnimationFrame(frameRef.current);
          frameRef.current = 0;
        }
      };
    }, [active, commitViewport, scrollElementRef]);

    useEffect(() => {
      const mediaQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
      const updateReducedMotion = () => {
        reducedMotionRef.current = mediaQuery.matches;
      };

      updateReducedMotion();
      mediaQuery.addEventListener("change", updateReducedMotion);

      return () =>
        mediaQuery.removeEventListener("change", updateReducedMotion);
    }, []);

    const visibleStartRow = Math.max(
      0,
      Math.floor(viewport.scrollTop / geometry.rowStride),
    );
    const visibleEndRow = Math.min(
      geometry.rowCount - 1,
      Math.floor((viewport.scrollTop + viewport.height) / geometry.rowStride),
    );
    const startRow = Math.max(0, visibleStartRow - OVERSCAN_ROWS);
    const endRow = Math.min(
      geometry.rowCount - 1,
      visibleEndRow + OVERSCAN_ROWS,
    );
    const startIndex = startRow * geometry.columns;
    const endIndex = Math.min(
      files.length - 1,
      (endRow + 1) * geometry.columns - 1,
    );
    const renderedIndices = useMemo(() => {
      if (!active || geometry.width < 1 || endIndex < startIndex) return [];

      const indices = Array.from(
        { length: endIndex - startIndex + 1 },
        (_, offset) => startIndex + offset,
      );

      return includeActiveOption(indices, selectedIndex);
    }, [active, endIndex, geometry.width, selectedIndex, startIndex]);

    useLayoutEffect(() => {
      if (!active) {
        animationsRef.current.forEach((animation) => animation.cancel());
        animationsRef.current.clear();
        layoutSnapshotRef.current = null;
        geometryRef.current = geometry;
        viewportRef.current = viewport;

        return;
      }

      const scrollAdjustment = pendingScrollAdjustmentRef.current;
      const element = scrollElementRef.current;

      if (scrollAdjustment !== null && element) {
        pendingScrollAdjustmentRef.current = null;
        element.scrollTop = scrollAdjustment.scrollTop;
      }

      const previous = layoutSnapshotRef.current;
      const columnsChanged =
        previous !== null &&
        previous.geometry.width > 0 &&
        previous.files === files &&
        previous.geometry.columns !== geometry.columns;

      if (columnsChanged && !reducedMotionRef.current && surfaceRef.current) {
        const now = performance.now();
        const panelTransition = panelTransitionRef.current;
        const followsPanelTransition =
          panelTransition.active ||
          now - panelTransition.completedAt < RECENT_PANEL_TRANSITION_MS;
        const duration = followsPanelTransition
          ? PANEL_REFLOW_DURATION_MS
          : DIRECT_REFLOW_DURATION_MS;
        const scrollDelta =
          scrollAdjustment?.rowDelta ?? viewport.scrollTop - previous.scrollTop;
        const layoutWidth = surfaceRef.current.clientWidth;
        const plans = Array.from(
          surfaceRef.current.querySelectorAll<HTMLElement>(
            "[data-grid-item-path]",
          ),
        )
          .map((item) => {
            const index = Number(item.dataset.gridItemIndex);
            const path = item.dataset.gridItemPath;

            if (
              !path ||
              !Number.isInteger(index) ||
              index < previous.startIndex ||
              index > previous.endIndex
            ) {
              return null;
            }

            const currentAnimation = animationsRef.current.get(path);
            const previousPosition = getItemPosition(
              index,
              previous.geometry,
              layoutWidth,
            );
            const nextPosition = getItemPosition(index, geometry, layoutWidth);
            // An interrupted animation is still in the previous grid's scroll
            // coordinates. Rebase both axes before animating to the next row.
            // A finished animation can still await its finish event. The
            // computed transform then already belongs to the new layout.
            const current =
              currentAnimation?.effect?.getComputedTiming().progress != null
                ? new DOMMatrixReadOnly(window.getComputedStyle(item).transform)
                : null;
            // Keep the animated offset relative to the row, just like left.
            // A second resize can narrow the same columns mid-animation.
            const span = Math.max(1, layoutWidth - geometry.rowStride);
            const fromX = Math.max(
              0,
              Math.min(previousPosition.x + (current?.m41 ?? 0), span),
            );
            const dx = (fromX - nextPosition.x) / span;
            const x = `calc(${dx * 100}cqw - ${dx * geometry.rowStride}px)`;
            const y = (current?.m42 ?? previousPosition.y) + scrollDelta;

            return {
              currentAnimation,
              fromTransform: `translate3d(${x}, ${y}px, 0)`,
              item,
              path,
              toTransform: getItemTransform(0, nextPosition.y),
            };
          })
          .filter((plan) => plan !== null);

        plans.forEach(
          ({ currentAnimation, fromTransform, item, path, toTransform }) => {
            currentAnimation?.cancel();
            item.style.willChange = "transform";

            const animation = item.animate(
              [{ transform: fromTransform }, { transform: toTransform }],
              {
                duration,
                easing: REFLOW_EASING,
              },
            );

            animationsRef.current.set(path, animation);
            animation.addEventListener(
              "finish",
              () => {
                if (animationsRef.current.get(path) === animation) {
                  animationsRef.current.delete(path);
                  item.style.willChange = "";
                }
              },
              { once: true },
            );
          },
        );
      }

      geometryRef.current = geometry;
      viewportRef.current = viewport;
      layoutSnapshotRef.current = {
        endIndex,
        files,
        geometry,
        scrollTop: viewport.scrollTop,
        startIndex,
      };
    }, [
      active,
      endIndex,
      files,
      geometry,
      scrollElementRef,
      startIndex,
      viewport,
    ]);

    useEffect(
      () => () => {
        animationsRef.current.forEach((animation) => animation.cancel());
        animationsRef.current.clear();
      },
      [],
    );

    useEffect(() => {
      if (!active || files.length === 0 || visibleEndRow < visibleStartRow) {
        return;
      }

      const prefetchStartRow = Math.max(
        0,
        visibleStartRow - PREFETCH_ROW_BUFFER,
      );
      const prefetchEndRow = Math.min(
        geometry.rowCount - 1,
        visibleEndRow + PREFETCH_ROW_BUFFER,
      );
      const visibleStartIndex = visibleStartRow * geometry.columns;
      const visibleEndIndex = Math.min(
        files.length - 1,
        (visibleEndRow + 1) * geometry.columns - 1,
      );
      const offScreenPaths: string[] = [];

      for (
        let index = prefetchStartRow * geometry.columns;
        index <=
        Math.min(files.length - 1, (prefetchEndRow + 1) * geometry.columns - 1);
        index += 1
      ) {
        if (index < visibleStartIndex || index > visibleEndIndex) {
          offScreenPaths.push(files[index].path);
        }
      }

      if (offScreenPaths.length === 0) return;

      const timer = window.setTimeout(() => {
        prefetchThumbnails(offScreenPaths);
      }, 500);

      return () => window.clearTimeout(timer);
    }, [
      active,
      files,
      geometry.columns,
      geometry.rowCount,
      prefetchThumbnails,
      visibleEndRow,
      visibleStartRow,
    ]);

    useImperativeHandle(
      ref,
      () => ({
        getColumns: () => geometryRef.current.columns,
        scrollToIndex: (index, align = "auto") => {
          const element = scrollElementRef.current;
          const currentGeometry = geometryRef.current;
          const viewportHeight =
            viewportRef.current.height || element?.clientHeight || 0;

          if (!element || index < 0 || index >= itemCountRef.current) return;

          const row = Math.floor(index / currentGeometry.columns);
          const itemStart = row * currentGeometry.rowStride;
          const itemEnd = itemStart + currentGeometry.cellSize;
          const viewportStart = element.scrollTop;
          const viewportEnd = viewportStart + viewportHeight;
          let nextScrollTop = viewportStart;

          if (align === "center") {
            nextScrollTop =
              itemStart - (viewportHeight - currentGeometry.cellSize) / 2;
          } else if (itemStart < viewportStart) {
            nextScrollTop = itemStart;
          } else if (itemEnd > viewportEnd) {
            nextScrollTop = itemEnd - viewportHeight;
          }

          element.scrollTop = clampScrollTop(
            nextScrollTop,
            currentGeometry,
            viewportHeight,
          );
        },
      }),
      [scrollElementRef],
    );

    return (
      <div
        ref={surfaceRef}
        style={{
          containerType: "inline-size",
          height: active ? `${geometry.totalHeight}px` : 0,
          position: "relative",
          width: "100%",
        }}
      >
        {renderedIndices.map((index) => {
          const file = files[index];

          return (
            <div
              key={file.path}
              data-grid-item-index={index}
              data-grid-item-path={file.path}
              style={{
                height: `${geometry.cellSize}px`,
                left: getItemLeft(index, geometry),
                position: "absolute",
                top: 0,
                transform: getItemBaseTransform(index, geometry),
                width: `${geometry.cellSize}px`,
              }}
            >
              <GridItem
                file={file}
                index={index}
                isActive={index === selectedIndex}
                isSelected={selectedPaths.has(file.path)}
                itemCount={files.length}
                showFileExtensionInGrid={showFileExtensionInGrid}
                showFileNameInGrid={showFileNameInGrid}
                onSelect={onSelect}
              />
            </div>
          );
        })}
      </div>
    );
  }),
);

VirtualGrid.displayName = "VirtualGrid";
