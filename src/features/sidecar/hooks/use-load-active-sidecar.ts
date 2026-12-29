import { useEffect } from "react";

import { recoveredDraft } from "../draft";
import { selectedPhoto } from "../selection";
import { useActiveSidecarStore as edits } from "../store/active-sidecar-store";

import { api } from "@/services/api";
import { useImageStore } from "@/store/image-store";

type UseLoadActiveSidecarOptions = {
  flushSidecar: () => Promise<boolean>;
};

export function useLoadActiveSidecar({
  flushSidecar,
}: UseLoadActiveSidecarOptions) {
  const path = useImageStore(selectedPhoto);
  const reload = edits((state) => state.reload);

  useEffect(() => {
    let cancelled = false;
    const current = () =>
      !cancelled && selectedPhoto(useImageStore.getState()) === path;

    async function select() {
      const before = edits.getState();

      if (before.imagePath === path && before.sidecar) return;
      if (before.saveError || !(await flushSidecar()) || !current()) return;
      // React can batch A → B → A. Recheck ownership after every await,
      // including the flush, before clearing or binding a new document.
      if (edits.getState().dirty) return;
      edits.getState().clearSidecar();
      if (!path) return;
      try {
        const saved = await api.sidecar.loadSidecar({ path });

        if (!current()) return;
        if (saved.source.path_hint !== path)
          throw new Error("The returned edit belongs to a different photo.");
        const draft = recoveredDraft(path, saved);

        edits.getState().hydrateSidecar(path, draft ?? saved);
        if (draft)
          edits.setState({
            dirty: true,
            saveError:
              "Recovered an unsaved edit from this Mac. Review it before saving.",
          });
      } catch (error) {
        if (!current()) return;
        edits.setState({
          loadError: String(error).replace(/^\[load_sidecar, .*?\]: /, ""),
        });
      }
    }

    void select();

    return () => {
      cancelled = true;
    };
  }, [flushSidecar, path, reload]);
}
