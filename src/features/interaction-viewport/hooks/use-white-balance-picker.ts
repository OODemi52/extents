import { useEffect, type RefObject } from "react";

import { sourceIsReady } from "../store/renderer-source";
import { useWhiteBalancePickerStore } from "../store/white-balance-picker-store";

import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { api } from "@/services/api";
import { useImageStore } from "@/store/image-store";

export function useWhiteBalancePicker(
  viewport: RefObject<HTMLDivElement | null>,
  path: string | null,
  active: boolean,
) {
  const armedPath = useWhiteBalancePickerStore((state) => state.imagePath);
  const session = useWhiteBalancePickerStore((state) => state.session);
  const armed = Boolean(active && path && path === armedPath);

  useEffect(() => {
    if (active && armedPath && path !== armedPath) {
      useWhiteBalancePickerStore.getState().cancel();
    }
  }, [active, armedPath, path]);

  useEffect(() => {
    const element = viewport.current;

    if (!armed || !element || !path) return;
    let current = true;
    let request = 0;
    // A rapid A → B → A can be batched into a single React render.
    const unsubscribe = useImageStore.subscribe((files, previous) => {
      if (
        files.selectedIndex !== previous.selectedIndex ||
        files.selectedIndex === null ||
        files.files[files.selectedIndex]?.path !== path ||
        (files.fileCollectionRevision !== previous.fileCollectionRevision &&
          files.lastFileCollectionChange?.kind === "replace")
      ) {
        request++;
      }
    });
    let start: { x: number; y: number } | null = null;
    const down = (event: PointerEvent) => {
      start =
        event.button === 0 && event.target === element
          ? { x: event.clientX, y: event.clientY }
          : null;
    };
    const cancelPointer = () => {
      start = null;
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        useWhiteBalancePickerStore.getState().cancel();
      }
    };
    const click = async (event: MouseEvent) => {
      if (event.button !== 0 || event.target !== element || !start) return;
      const moved = Math.hypot(
        event.clientX - start.x,
        event.clientY - start.y,
      );

      start = null;
      if (moved > 4) return;
      const selection = useActiveSidecarStore.getState();

      if (
        !sourceIsReady(path) ||
        selection.imagePath !== path ||
        !selection.sidecar
      )
        return;
      useWhiteBalancePickerStore.setState({ error: null });
      const id = ++request;
      const stillCurrent = () => {
        const files = useImageStore.getState();
        const live = useActiveSidecarStore.getState();

        return (
          current &&
          sourceIsReady(path) &&
          id === request &&
          useWhiteBalancePickerStore.getState().session === session &&
          files.selectedIndex !== null &&
          files.files[files.selectedIndex]?.path === path &&
          live.imagePath === path &&
          live.pickRevision === selection.pickRevision
        );
      };
      const scale = window.devicePixelRatio || 1;

      try {
        const whiteBalance = await api.renderer.pickWhiteBalance({
          path,
          x: event.clientX * scale,
          y: event.clientY * scale,
        });

        const live = useActiveSidecarStore.getState();

        if (!stillCurrent() || !live.sidecar) return;
        live.setSidecar({
          ...live.sidecar,
          recipe: {
            ...live.sidecar.recipe,
            white_balance: whiteBalance,
            temperature: 0,
            tint: 0,
          },
        });
        useWhiteBalancePickerStore.getState().cancel();
      } catch (error) {
        if (stillCurrent())
          useWhiteBalancePickerStore.setState({
            error: String(error).replace(/^\[pick_white_balance, .*?\]: /, ""),
          });
      }
    };

    element.addEventListener("pointerdown", down);
    element.addEventListener("pointercancel", cancelPointer);
    element.addEventListener("click", click);
    window.addEventListener("keydown", escape, true);

    return () => {
      current = false;
      unsubscribe();
      element.removeEventListener("pointerdown", down);
      element.removeEventListener("pointercancel", cancelPointer);
      element.removeEventListener("click", click);
      window.removeEventListener("keydown", escape, true);
    };
  }, [armed, path, session, viewport]);

  return armed;
}
