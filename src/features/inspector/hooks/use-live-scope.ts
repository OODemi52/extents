import type {
  DisplayScope,
  DisplayScopeKind,
  GamutScope,
  GamutScopeRequest,
} from "@/types/inspection";
import type { AdjustmentField, EditRecipe } from "@/types/sidecar";

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { useRendererSource } from "@/features/interaction-viewport/store/renderer-source";
import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { api } from "@/services/api";
import { useImageStore } from "@/store/image-store";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

// At most 24 captures/second during an edit. Longer frames naturally slow the single-flight loop.
const SAMPLE_INTERVAL_MS = 42;
const SETTLED_AFTER_MS = 84;
const fields = Object.keys(DEFAULT_EDIT_RECIPE) as AdjustmentField[];

type ScopeKind = DisplayScopeKind | "cube";
type ScopeFrame = GamutScope | DisplayScope;
type Source = Pick<GamutScopeRequest, "path" | "processVersion"> & {
  kind: ScopeKind;
  requestId: number;
};
type Capture = { source: Source; data?: ScopeFrame; error?: string };
// Detail and Inspector share one native renderer. A submitted readback can finish after unmount.
let inFlight: Promise<ScopeFrame | null> | null = null;

function recipesMatch(a: EditRecipe, b: EditRecipe) {
  if (fields.some((field) => Math.fround(a[field]) !== Math.fround(b[field])))
    return false;
  const left = a.white_balance,
    right = b.white_balance;

  if (left?.mode !== right?.mode) return false;
  if (left?.mode === "custom" && right?.mode === "custom") {
    return (
      Math.fround(left.kelvin) === Math.fround(right.kelvin) &&
      Math.fround(left.tint) === Math.fround(right.tint)
    );
  }

  return true;
}

export function useLiveScope(kind: ScopeKind, active: boolean) {
  const path = useImageStore((state) =>
    !active || state.selectedIndex === null
      ? null
      : state.files[state.selectedIndex]?.path,
  );
  const sidecar = useActiveSidecarStore((state) =>
    state.imagePath === path ? state.sidecar : null,
  );
  const requestId = useRendererSource((state) =>
    state?.phase === "ready" && state.path === path ? state.requestId : null,
  );
  const failed = useRendererSource(
    (state) => state?.path === path && state?.phase === "failed",
  );
  const recipe = sidecar?.recipe;
  const version = sidecar?.process_version;
  const source = useMemo<Source | null>(
    () =>
      path && version === 1 && requestId !== null
        ? { path, processVersion: version, kind, requestId }
        : null,
    [path, version, kind, requestId],
  );
  const [capture, setCapture] = useState<Capture | null>(null);
  const latest = useRef(recipe);
  const notify = useRef<((edited: boolean) => void) | null>(null);

  useLayoutEffect(() => {
    latest.current = recipe;
    notify.current?.(true);
  }, [recipe]);

  useEffect(() => {
    if (!source) return;
    const selected = source;
    let active = true,
      busy = false,
      accepted = false,
      dirty = false;
    let retries = 0,
      nextRead = 0,
      lastEdit = -Infinity;
    let timer: number | undefined,
      scheduled = Infinity;

    function schedule(delay = 0) {
      if (!active || busy) return;
      const now = performance.now();
      const at = Math.max(nextRead, now + delay);

      if (at >= scheduled) return;
      window.clearTimeout(timer);
      scheduled = at;
      timer = window.setTimeout(read, Math.ceil(at - now));
    }

    function reportError(error: string) {
      setCapture((old) => ({
        source: selected,
        data: old?.source === selected ? old.data : undefined,
        error,
      }));
    }

    async function read() {
      scheduled = Infinity;
      busy = true;
      // Serialize captures when changing panels, photos or process versions.
      if (inFlight) await inFlight.catch(() => null);
      const expected = latest.current;

      if (!active || !expected) {
        busy = false;

        return;
      }
      dirty = false;
      const now = performance.now();
      const exact = !accepted || now - lastEdit >= SETTLED_AFTER_MS;

      nextRead = now + SAMPLE_INTERVAL_MS;
      const { kind, path, processVersion } = selected;
      const request = {
        path,
        processVersion,
        ...(exact && { recipe: expected }),
      };
      const task =
        kind === "cube"
          ? api.renderer.getGamutScope(request)
          : api.renderer.getDisplayScope({ ...request, kind });

      inFlight = task;
      let retryAfter: number | null = null;

      try {
        const data = await task;

        if (!active) return;
        if (
          data?.sourcePath === selected.path &&
          data.processVersion === selected.processVersion &&
          (!exact || recipesMatch(data.recipe, expected)) &&
          (accepted ||
            (latest.current && recipesMatch(data.recipe, latest.current))) &&
          ("kind" in data
            ? data.kind === selected.kind
            : selected.kind === "cube")
        ) {
          accepted = true;
          setCapture({ source: selected, data });
          retries = 0;
          if (!exact) {
            retryAfter = Math.max(
              0,
              lastEdit + SETTLED_AFTER_MS - performance.now(),
            );
          }
        } else if (retries < 7) {
          retryAfter = Math.min(1000, SAMPLE_INTERVAL_MS * 2 ** retries++);
        } else {
          reportError("Waiting for the full-resolution image and its edits.");
        }
      } catch (error) {
        if (active) reportError(String(error));
      } finally {
        if (inFlight === task) inFlight = null;
        busy = false;
        if (dirty) schedule();
        else if (retryAfter !== null) schedule(retryAfter);
      }
    }

    function refresh(edited: boolean) {
      dirty = true;
      retries = 0;
      if (edited) lastEdit = performance.now();
      schedule();
    }
    notify.current = refresh;
    schedule();

    return () => {
      active = false;
      notify.current = null;
      window.clearTimeout(timer);
    };
  }, [source]);

  const current = capture?.source === source ? capture : null;

  return {
    failed,
    data: current?.data,
    error: current?.error,
    updating: Boolean(
      current?.data && recipe && !recipesMatch(current.data.recipe, recipe),
    ),
    retry: () => notify.current?.(false),
  };
}
