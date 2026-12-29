// Mount the real folder hook in an isolated frame. Only picker replies and
// Tauri scan events are simulated. No photo or directory is opened.
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useFolderScanner } from "@/hooks/use-folder-scanner";
import { useImageStore as album } from "@/store/image-store";
import { useFileSystemStore as tree } from "@/features/file-browser/store/file-system-store";

let picked;
const events = new Map();
const scans = [];
const warnings = [];
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
window.__TAURI_INTERNALS__ = {
  transformCallback: (callback) => callback,
  async invoke(command, args) {
    switch (command) {
      case "plugin:dialog|open":
        return picked;
      case "plugin:path|dirname":
        return args.path.slice(0, args.path.lastIndexOf("/"));
      case "plugin:dialog|message":
        return warnings.push(args.message);
      case "plugin:event|listen":
        events.set(args.event, args.handler);
        return events.size;
      case "plugin:event|unlisten":
        return events.delete(args.event);
      case "start_folder_scan":
        return scans.push(args.folderPath);
      default:
        throw Error(command);
    }
  },
};

function Scanner() {
  const { openFile, openFolder } = useFolderScanner();
  useEffect(() => {
    window.scan = {
      scans,
      warnings,
      openFolder,
      choose: (path) => tree.getState().selectItem(path),
      open(path) {
        picked = path;
        return openFile();
      },
      selected() {
        const { files, selectedIndex } = album.getState();
        return files[selectedIndex]?.path ?? null;
      },
      batch(path) {
        const fileName = path.split("/").pop();
        events.get("folder-scan-batch")({
          payload: [{ path, fileName, edited: false }],
        });
      },
      finish: () => events.get("folder-scan-complete")(),
      fail: () => events.get("folder-scan-error")({ payload: "unreadable" }),
    };
  }, [openFile, openFolder]);
  return null;
}

createRoot(document.body).render(
  <QueryClientProvider client={new QueryClient()}>
    <Scanner />
  </QueryClientProvider>,
);
