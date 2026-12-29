import type { CommandArgs, PresentationFrame } from "@/types/commands";

import { create } from "zustand";

import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { api } from "@/services/api";
import { useImageTransformStore } from "@/store/transform-store";
import { IMAGE_FIT_SCALE } from "@/types/image-transform";

type Source = {
  path: string;
  requestId: number | null;
  phase: "opening" | "pending" | "developing" | "ready" | "failed";
  deferred: boolean;
  proxyPath: string | null;
  showingProxy: boolean;
  profileFallback?: boolean;
  dimensions?: [width: number, height: number];
  error?: string;
};

// Detail and Inspector share a single native renderer. Keep the same request
// alive across view switches, even if the initiating component unmounts.
export const useRendererSource = create<Source | null>(() => null);

export function sourceIsReady(path: string | null) {
  const source = useRendererSource.getState();

  return source?.phase === "ready" && source.path === path;
}

function fail(source: Source, error: unknown) {
  const message = String(error).replace(/^\[.*?\]: (?:Error: )?/, "");

  useRendererSource.setState(
    {
      ...source,
      phase: "failed",
      error: message,
      showingProxy: false,
    },
    true,
  );
}

export function clearRendererSource() {
  if (!useRendererSource.getState()) return;
  useRendererSource.setState(null, true);
  useImageTransformStore.getState().resetTransform();
  void api.renderer.clearRenderer().catch((error) => window.reportError(error));
}

export function selectRendererSource(
  path: string | null,
  viewport: CommandArgs["update_viewport"] & { frame: PresentationFrame },
  deferred: boolean,
) {
  if (!path) return clearRendererSource();
  if (useRendererSource.getState()?.path === path) return;
  useImageTransformStore.getState().resetTransform();
  const opening: Source = {
    path,
    requestId: null,
    phase: "opening",
    deferred,
    proxyPath: null,
    showingProxy: false,
  };

  useRendererSource.setState(opening, true);
  const edits = useActiveSidecarStore.getState();

  void api.renderer
    .loadImage({
      path,
      ...(edits.imagePath === path &&
        edits.sidecar && { sidecar: edits.sidecar }),
      viewportX: viewport.x,
      viewportY: viewport.y,
      viewportWidth: viewport.width,
      viewportHeight: viewport.height,
      frame: viewport.frame,
      fitScale: IMAGE_FIT_SCALE,
    })
    .then((requestId) => {
      // A → B → A can have two outstanding receipts with the same path.
      if (useRendererSource.getState() === opening) {
        useRendererSource.setState(
          { ...opening, requestId, phase: "pending" },
          true,
        );
      }
    })
    .catch((error) => {
      if (useRendererSource.getState() === opening) fail(opening, error);
    });
}

export function retryRendererSource(path: string) {
  const source = useRendererSource.getState();

  if (source?.path === path && source.phase === "failed")
    useRendererSource.setState(null, true);
}

export function showProxy(requestId: number, path: string) {
  const source = useRendererSource.getState();

  if (
    source?.requestId !== requestId ||
    source.proxyPath === path ||
    (source.phase !== "pending" && source.phase !== "developing")
  )
    return;
  useRendererSource.setState({ ...source, proxyPath: path }, true);
  void api.renderer
    .swapRequestedTexture({ sourcePath: source.path, path, requestId })
    .then((dimensions) => {
      const current = useRendererSource.getState();

      if (
        current?.requestId === requestId &&
        (current.phase === "pending" || current.phase === "developing")
      ) {
        // The thumbnail receipt may trail a larger preview of the same photo.
        if (
          current.dimensions &&
          Math.max(...current.dimensions) >= Math.max(...dimensions)
        )
          return;
        useRendererSource.setState(
          { ...current, showingProxy: true, dimensions },
          true,
        );
      }
    })
    // A missing cache entry or a completed full render needs no fallback here.
    .catch(() => {});
}

export function developSource(requestId: number) {
  const source = useRendererSource.getState();

  if (source?.requestId !== requestId || source.phase !== "pending") return;
  useRendererSource.setState({ ...source, phase: "developing" }, true);
  void api.renderer
    .startFullImageLoad({ path: source.path, requestId })
    .then((info) => {
      if (useRendererSource.getState()?.requestId === requestId)
        useRendererSource.setState(
          {
            ...source,
            phase: "ready",
            showingProxy: false,
            profileFallback: info?.profileFallback,
            dimensions: info?.dimensions,
          },
          true,
        );
    })
    .catch((error) => {
      if (useRendererSource.getState()?.requestId === requestId)
        fail(source, error);
    });
}
