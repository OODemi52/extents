import { useEffect } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { forgetDraft, keepDraft } from "../draft";
import { useActiveSidecarStore as edits } from "../store/active-sidecar-store";

import { api } from "@/services/api";

const SAVE_DELAY_MS = 750;
let pending: Promise<boolean> | null = null;

// All callers join the same writer. A newer edit made while a save was in
// flight inherits its receipt, but is never marked clean by that receipt.
async function writeChanges(): Promise<boolean> {
  while (edits.getState().dirty) {
    const { session, imagePath, sidecar } = edits.getState();

    if (!imagePath || !sidecar) return false;
    edits.setState({ saving: true });
    try {
      const revision = await api.sidecar.saveSidecar({
        path: imagePath,
        sidecar,
      });
      const live = edits.getState();

      if (live.session !== session || !live.sidecar) return false;
      if (!revision?.document || revision.source !== sidecar.revision.source) {
        throw new Error("The editor could not confirm the saved revision.");
      }
      const dirty = live.sidecar.recipe !== sidecar.recipe;
      const next = { ...live.sidecar, revision };

      if (dirty) keepDraft(imagePath, next);
      else forgetDraft(imagePath);
      edits.setState({ sidecar: next, dirty, saving: dirty, saveError: null });
    } catch (error) {
      const live = edits.getState();

      if (live.session !== session) return false;
      if (live.sidecar) keepDraft(imagePath, live.sidecar);
      edits.setState({
        saving: false,
        saveError: String(error).replace(/^\[save_sidecar, .*?\]: /, ""),
      });

      return false;
    }
  }

  return true;
}

export function flushSidecar(): Promise<boolean> {
  if (pending) return pending;
  if (!edits.getState().dirty) return Promise.resolve(true);
  pending = writeChanges().finally(() => {
    pending = null;
  });

  return pending;
}

export async function retrySave() {
  if (await flushSidecar()) edits.getState().requestReload();
}

export function useSaveActiveSidecar() {
  const dirty = edits((state) => state.dirty);
  const recipe = edits((state) => state.sidecar?.recipe);
  const error = edits((state) => state.saveError);

  useEffect(() => {
    if (!dirty || error) return;
    const timer = window.setTimeout(() => {
      void flushSidecar();
    }, SAVE_DELAY_MS);

    return () => window.clearTimeout(timer);
  }, [recipe, dirty, error]);

  useEffect(() => {
    // Persist only the small edit, throttled separately from disk saves.
    let timer: number | undefined;
    const backup = () => {
      timer = undefined;
      const { imagePath, sidecar, dirty } = edits.getState();
      if (dirty && imagePath && sidecar) keepDraft(imagePath, sidecar);
    };
    const unsubscribe = edits.subscribe(({ dirty }) => {
      if (dirty && timer === undefined) timer = window.setTimeout(backup, 100);
    });

    window.addEventListener("pagehide", backup);
    const appWindow = isTauri() ? getCurrentWindow() : null;
    const listener = appWindow?.onCloseRequested(async (event) => {
      if (!edits.getState().dirty) return;
      event.preventDefault();
      backup();
      if (
        !edits.getState().saveError &&
        (await flushSidecar()) &&
        !edits.getState().dirty
      )
        await appWindow.close();
    });

    return () => {
      window.removeEventListener("pagehide", backup);
      unsubscribe();
      window.clearTimeout(timer);
      if (listener) void listener.then((off) => off());
      backup();
    };
  }, []);

  return { flushSidecar };
}
