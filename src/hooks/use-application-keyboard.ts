import { useEffect } from "react";

import { getFilteredPaths } from "@/features/filter/hooks/use-filtered-files";
import { useScrubbing } from "@/features/gallery/hooks/use-scrubbing";
import { useImageStore } from "@/store/image-store";
import { useLayoutStore } from "@/store/layout-store";

const PHOTO_NAVIGATION = '[data-photo-navigation="true"]';

const getAdjacentPhotoIndex = (delta: -1 | 1, jump: boolean) => {
  const filteredPaths = getFilteredPaths();

  if (filteredPaths.length === 0) return null;

  const { files, selectedIndex } = useImageStore.getState();
  const currentPath =
    selectedIndex !== null ? (files[selectedIndex]?.path ?? null) : null;
  const currentFilteredIndex = currentPath
    ? filteredPaths.indexOf(currentPath)
    : -1;
  const baseIndex =
    currentFilteredIndex >= 0
      ? currentFilteredIndex
      : delta > 0
        ? -1
        : filteredPaths.length;
  const nextFilteredIndex = Math.min(
    Math.max(baseIndex + delta, 0),
    filteredPaths.length - 1,
  );
  const nextPath = jump
    ? filteredPaths[delta > 0 ? filteredPaths.length - 1 : 0]
    : filteredPaths[nextFilteredIndex];

  if (!nextPath || nextPath === currentPath) return null;

  const nextFileIndex = files.findIndex((file) => file.path === nextPath);

  return nextFileIndex >= 0 ? nextFileIndex : null;
};

export function useApplicationKeyboard() {
  const { startScrubbing } = useScrubbing();

  useEffect(() => {
    let pointerWorkspace: Element | null = null;
    const rememberWorkspace = (event: PointerEvent) => {
      pointerWorkspace =
        event.target instanceof Element
          ? event.target.closest(PHOTO_NAVIGATION)
          : null;
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.altKey) return;

      const target = event.target;
      // The listbox and an individual focused photo can both own navigation.
      // Embedded controls (including range inputs) keep their own arrow keys.
      const workspace =
        target instanceof Element &&
        target.matches(`${PHOTO_NAVIGATION}, [role="option"]`)
          ? target.closest(PHOTO_NAVIGATION)
          : null;

      if (event.key === "Tab") {
        // Keep the panel shortcut after clicking a photo. Tab from controls
        // and keyboard navigation through the workspace must still move focus.
        const shortcut = workspace && workspace === pointerWorkspace;

        pointerWorkspace = null;
        if (shortcut && !event.shiftKey && !event.ctrlKey && !event.metaKey) {
          event.preventDefault();
          useLayoutStore.getState().toggleSidePanels();
        }

        return;
      }

      if (!workspace && target !== document.body) return;
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      if (!workspace && (event.metaKey || event.ctrlKey)) return;

      event.preventDefault();
      const nextIndex = getAdjacentPhotoIndex(
        event.key === "ArrowLeft" ? -1 : 1,
        event.metaKey || event.ctrlKey,
      );

      if (nextIndex === null) return;

      startScrubbing();
      useImageStore.getState().selectSingleByIndex(nextIndex);
    };

    window.addEventListener("pointerdown", rememberWorkspace, true);
    window.addEventListener("keydown", handleKeyDown);

    return () => {
      window.removeEventListener("pointerdown", rememberWorkspace, true);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [startScrubbing]);
}
