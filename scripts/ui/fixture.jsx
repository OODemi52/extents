// The actual shell and stores run in Chrome. Only the Tauri bridge is a fixture.
// No OS files, network access, image codecs or GPU calls are used.
import { recoveredDraft, keepDraft } from "../../src/features/sidecar/draft";
import capability from "../../src-tauri/capabilities/default.json";
import { useImageStore as album } from "@/store/image-store";
import { useImageTransformStore as transform } from "@/store/transform-store";
import { useSettingsStore as settings } from "@/features/settings/stores/settings-store";
import { useLayoutStore as layout } from "@/store/layout-store";
import { useActiveSidecarStore as edits } from "@/features/sidecar/store/active-sidecar-store";
import { flushSidecar } from "@/features/sidecar/hooks/use-save-active-sidecar";
import { DEFAULT_EDIT_RECIPE as neutral } from "@/types/sidecar";

const files = ["A.png", "B.png", "C.png"].map((fileName) => ({
  path: fileName,
  fileName,
  width: 960,
  height: 640,
  fileSize: 10240,
}));
const disk = new Map(
  files.map(({ path }) => [
    path,
    {
      recipe: { ...neutral },
      version: 1,
      process_version: 1,
      source: { path_hint: path },
      revision: { source: path, document: null },
    },
  ]),
);
let sequence = 0;
const pending = new Map();
const hold = new Set();
const writes = [];
const state = () => {
  const s = edits.getState();
  const a = album.getState();
  return {
    selected: a.files[a.selectedIndex]?.path,
    owner: s.imagePath,
    ev: s.sidecar?.recipe.exposure_ev,
    saving: s.saving,
    dirty: s.dirty,
    failure: s.saveError,
    loadError: s.loadError,
    busy: [...pending.keys()],
    writes,
    disk: Object.fromEntries(
      [...disk].map(([k, v]) => [k, v.recipe.exposure_ev]),
    ),
  };
};
const gate = async (key) => {
  if (hold.delete(key))
    await new Promise((resolve, reject) =>
      pending.set(key, { resolve, reject }),
    );
};

// Let the installed Tauri Window API decide when to destroy the window.
// The native close command raises another close request after a dirty save.
const callbacks = new Map();
const windowCalls = [];
const closeEvent = "tauri://close-requested";
let closeHandler;
const requestClose = () =>
  callbacks.get(closeHandler)({ event: closeEvent, id: closeHandler });

window.isTauri = true;
window.ui = {
  prefetches: [],
  windowCalls,
  requestClose,
  recoveredDraft,
  keepDraft,
  previousExposure(path, ev) {
    disk.get(path).previous_exposure = ev;
  },
  state,
  flush: flushSidecar,
  select: (i) => album.getState().selectSingleByIndex(i),
  hold: (key) => hold.add(key),
  release(key, error) {
    const task = pending.get(key);
    if (!task) throw new Error("Missing held operation " + key);
    pending.delete(key);
    if (error) task.reject(new Error(error));
    else task.resolve();
  },
  outside(path, ev) {
    const d = disk.get(path);
    d.recipe.exposure_ev = ev;
    d.revision.document = "external-" + ++sequence;
  },
  album,
  layout,
  settings,
  transform,
  edits,
};
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
window.__TAURI_INTERNALS__ = {
  metadata: {
    currentWindow: { label: "main" },
    currentWebview: { label: "main" },
  },
  convertFileSrc: () => "",
  transformCallback(callback) {
    const id = ++sequence;
    callbacks.set(id, callback);
    return id;
  },
  unregisterCallback(id) {
    callbacks.delete(id);
  },
  async invoke(cmd, args) {
    if (cmd === "plugin:event|listen" && args.event === closeEvent) {
      closeHandler = args.handler;
      return closeHandler;
    }
    if (cmd === "plugin:window|close" || cmd === "plugin:window|destroy") {
      const action = cmd.split("|")[1];
      if (
        args.label !== "main" ||
        capability.windows.length !== 1 ||
        capability.windows[0] !== args.label ||
        !capability.permissions.includes(`core:window:allow-${action}`)
      )
        throw new Error(`Missing main-only permission for ${cmd}`);
      windowCalls.push(action);
      if (action === "close") return requestClose();
      return;
    }
    if (cmd === "get_home_dir") return "/Photos";
    if (cmd === "load_sidecar") {
      const current = structuredClone(disk.get(args.path));
      await gate("load:" + args.path);
      return current;
    }
    if (cmd === "save_sidecar") {
      const { path, sidecar } = args;
      const d = disk.get(path);
      writes.push({
        path,
        ev: sidecar.recipe.exposure_ev,
        revision: sidecar.revision.document,
      });
      await gate("save:" + path);
      if (
        d.revision.document !== sidecar.revision.document ||
        sidecar.revision.source !== path
      )
        throw Error("Another edit was saved.");
      d.recipe = structuredClone(sidecar.recipe);
      d.revision.document = "edit-" + ++sequence;
      return structuredClone(d.revision);
    }
    if (cmd === "get_source_white_balance")
      return {
        mode: "as_shot",
        kelvin: 5200,
        tint: 0,
        asShotKelvin: 5200,
        asShotTint: 0,
        cameraCalibrated: false,
      };
    if (cmd.includes("menu|new")) return [++sequence, args?.id || "menu"];
    if (/annotation|exif|list_|directories|get_children/.test(cmd)) return [];
    if (cmd.includes("inspection")) return { hasImage: false };
    if (cmd.includes("fullscreen")) return false;
    if (cmd.includes("cache_size")) return 0;
    if (cmd.includes("listen")) return 1;
    if (cmd === "prefetch_thumbnails") window.ui.prefetches.push(args.paths);
    if (cmd === "load_image") return ++sequence;
    return null;
  },
};
layout.getState().setInspectorEnabled(true);
album.getState().setFiles(files);
window.ui.select(0);
require("../../src/main.tsx");
