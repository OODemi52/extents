import { useCallback, useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { message, open } from "@tauri-apps/plugin-dialog";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { dirname } from "@tauri-apps/api/path";

import { useImageStore } from "@/store/image-store";
import { FileMetadata } from "@/types/image";
import { useFileSystemStore } from "@/features/file-browser/store/file-system-store";
import { useFilterStore } from "@/features/filter/stores/filter-store";
import { clearRendererSource } from "@/features/interaction-viewport/store/renderer-source";
import { flushSidecar } from "@/features/sidecar/hooks/use-save-active-sidecar";
import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { api } from "@/services/api";

const SUPPORTED_IMAGE_EXTENSIONS = [
  "jpg",
  "jpeg",
  "png",
  "gif",
  "bmp",
  "tif",
  "tiff",
  "webp",
  "3fr",
  "ari",
  "arw",
  "cr2",
  "cr3",
  "crm",
  "crw",
  "dcr",
  "dcs",
  "dng",
  "erf",
  "fff",
  "iiq",
  "kdc",
  "mef",
  "mos",
  "mrw",
  "nef",
  "nrw",
  "orf",
  "ori",
  "pef",
  "qtk",
  "raf",
  "rw2",
  "rwl",
  "srw",
  "x3f",
];

const SCAN_PUBLISH_INTERVAL_MS = 50;

const normalizeDialogPath = (value: unknown): string | null => {
  if (!value) return null;
  if (typeof value === "string") return value;
  if (Array.isArray(value)) return value[0] ?? null;
  if (typeof value === "object" && "path" in value) {
    const path = (value as { path?: unknown }).path;

    return typeof path === "string" ? path : null;
  }

  return null;
};

type FolderRequest = {
  folderPath: string;
  source: "picker" | "tree";
  initialFilePath: string | null;
};

type OpenFolder = (
  path?: string | null,
  source?: FolderRequest["source"],
  initialFilePath?: string | null,
) => Promise<void>;

export function useFolderScanner() {
  const queryClient = useQueryClient();
  const setFiles = useImageStore((state) => state.setFiles);
  const appendFiles = useImageStore((state) => state.appendFiles);
  const setCurrentImageData = useImageStore(
    (state) => state.setCurrentImageData,
  );
  const setCurrentFolderPath = useImageStore(
    (state) => state.setCurrentFolderPath,
  );
  const setIsLoading = useImageStore((state) => state.setIsLoading);
  const setFolderScanError = useImageStore((state) => state.setFolderScanError);
  const selectSingleByIndex = useImageStore(
    (state) => state.selectSingleByIndex,
  );

  const lastOpenedFolder = useRef<string | null>(null);
  const prevSelectedIdRef = useRef<string | null>(null);
  const queuedFolderRequest = useRef<FolderRequest | null>(null);
  const openFolderRef = useRef<OpenFolder | null>(null);
  const requestedPhoto = useRef<string | null>(null);

  const selectRequestedPhoto = useCallback(
    (selectFirst = false) => {
      const { files } = useImageStore.getState();
      const path = requestedPhoto.current;
      const index = path
        ? files.findIndex((file) => file.path === path)
        : selectFirst
          ? 0
          : -1;

      if (!files[index]) return;
      requestedPhoto.current = null;
      selectSingleByIndex(index);
    },
    [selectSingleByIndex],
  );

  const pendingBatch = useRef<FileMetadata[]>([]);
  const flushTimer = useRef<number | null>(null);

  const schedulePendingBatch = useCallback(() => {
    if (flushTimer.current !== null) return;

    flushTimer.current = window.setTimeout(() => {
      flushTimer.current = null;

      if (!pendingBatch.current.length) return;

      const payload = pendingBatch.current;

      pendingBatch.current = [];
      appendFiles(payload);
    }, SCAN_PUBLISH_INTERVAL_MS);
  }, [appendFiles]);

  const flushPendingBatch = useCallback(() => {
    if (flushTimer.current !== null) {
      clearTimeout(flushTimer.current);

      flushTimer.current = null;
    }

    if (!pendingBatch.current.length) return;

    const payload = pendingBatch.current;

    pendingBatch.current = [];
    appendFiles(payload);
  }, [appendFiles]);

  const scanListeners = useRef<{
    batch?: UnlistenFn;
    complete?: UnlistenFn;
    error?: UnlistenFn;
  }>({});
  const cleanupScanListeners = useCallback(() => {
    scanListeners.current.batch?.();

    scanListeners.current.complete?.();

    scanListeners.current.error?.();

    scanListeners.current = {};

    if (flushTimer.current !== null) {
      clearTimeout(flushTimer.current);

      flushTimer.current = null;
    }

    pendingBatch.current = [];
  }, []);
  const finishScan = useCallback(() => {
    setIsLoading(false);
    cleanupScanListeners();

    const nextRequest = queuedFolderRequest.current;

    queuedFolderRequest.current = null;

    if (!nextRequest) return;

    queueMicrotask(() => {
      void openFolderRef.current?.(
        nextRequest.folderPath,
        nextRequest.source,
        nextRequest.initialFilePath,
      );
    });
  }, [cleanupScanListeners, setIsLoading]);

  const clearResults = useCallback(() => {
    setFiles([]);
    setCurrentImageData(null);
    // Grid and checkpoint review retain the native image. Even a matching
    // pathname can refer to a new file after a rescan. Discard outstanding
    // proxy queries too, so late replies cannot fill the new selection.
    clearRendererSource();
    queryClient.removeQueries({ queryKey: ["thumbnail"] });
    queryClient.removeQueries({ queryKey: ["image-preview"] });
  }, [queryClient, setCurrentImageData, setFiles]);

  const openFolder: OpenFolder = useCallback(
    async (
      path: string | null = null,
      source: "picker" | "tree" = "picker",
      initialFilePath: string | null = null,
    ) => {
      const folderPath = normalizeDialogPath(
        path ?? (await open({ directory: true })),
      );

      if (!folderPath) return;

      if (useImageStore.getState().isLoading) {
        if (folderPath !== lastOpenedFolder.current) {
          queuedFolderRequest.current = { folderPath, source, initialFilePath };

          return;
        }

        queuedFolderRequest.current = null;
        if (initialFilePath) {
          requestedPhoto.current = initialFilePath;
          useImageStore.getState().deselectAll();
          useFilterStore.getState().clearFilters();
          flushPendingBatch();
          selectRequestedPhoto();
        }

        return;
      }

      requestedPhoto.current = initialFilePath;
      setIsLoading(true);
      clearResults();
      if (initialFilePath || folderPath !== lastOpenedFolder.current) {
        useFilterStore.getState().clearFilters();
      }
      lastOpenedFolder.current = folderPath;
      setCurrentFolderPath(folderPath);
      setFolderScanError(null);

      if (source === "picker") {
        useFileSystemStore.getState().selectItem(folderPath);
      }

      let isFirstBatch = true;
      const failScan = (error: unknown) => {
        console.error("Folder scan failed:", error);
        clearResults();
        setFolderScanError("This folder could not be scanned.");
        finishScan();
      };

      try {
        // A fast first batch can select the same pathname while the previous
        // edit is still saving. Join its writer before reading new files.
        // Failed saves stay with the existing draft and its recovery controls.
        const previous = useActiveSidecarStore.getState();

        if (previous.dirty && !previous.saveError) await flushSidecar();

        scanListeners.current.batch = await listen<FileMetadata[]>(
          "folder-scan-batch",
          ({ payload }) => {
            if (!payload.length) return;

            if (isFirstBatch) {
              isFirstBatch = false;
              setFiles(payload);
              selectRequestedPhoto(true);
            } else {
              pendingBatch.current.push(...payload);

              if (
                requestedPhoto.current &&
                payload.some((file) => file.path === requestedPhoto.current)
              ) {
                flushPendingBatch();
                selectRequestedPhoto();
              } else {
                schedulePendingBatch();
              }
            }
          },
        );

        scanListeners.current.complete = await listen(
          "folder-scan-complete",
          () => {
            flushPendingBatch();

            if (requestedPhoto.current && !queuedFolderRequest.current) {
              const name = requestedPhoto.current.split(/[\\/]/).pop();

              requestedPhoto.current = null;
              void message(
                `“${name}” was not found among the supported, visible photos in this folder.`,
                {
                  kind: "warning",
                  title: "Photo unavailable",
                },
              );
            }

            finishScan();
          },
        );

        scanListeners.current.error = await listen<string>(
          "folder-scan-error",
          ({ payload }) => failScan(payload),
        );

        await api.fs.startFolderScan({ folderPath });
      } catch (error) {
        failScan(error);
      }
    },
    [
      clearResults,
      finishScan,
      flushPendingBatch,
      schedulePendingBatch,
      setCurrentFolderPath,
      setFolderScanError,
      setFiles,
      setIsLoading,
      selectRequestedPhoto,
    ],
  );

  useEffect(() => {
    openFolderRef.current = openFolder;

    return () => {
      openFolderRef.current = null;
    };
  }, [openFolder]);

  const openFile = useCallback(async () => {
    const selectedPath = normalizeDialogPath(
      await open({
        directory: false,
        multiple: false,
        filters: [
          {
            name: "Supported photos",
            extensions: SUPPORTED_IMAGE_EXTENSIONS,
          },
        ],
      }),
    );

    if (!selectedPath) return;

    const folderPath = await dirname(selectedPath);

    await openFolder(folderPath, "picker", selectedPath);
  }, [openFolder]);

  useEffect(() => {
    const unsubscribe = useFileSystemStore.subscribe((state) => {
      const currentSelected =
        state.selectedId && state.selectedId.length > 0
          ? state.selectedId
          : null;

      if (
        currentSelected &&
        currentSelected !== prevSelectedIdRef.current &&
        (currentSelected !== lastOpenedFolder.current ||
          queuedFolderRequest.current)
      ) {
        prevSelectedIdRef.current = currentSelected;
        openFolder(currentSelected, "tree");
      }
      prevSelectedIdRef.current = currentSelected;
    });

    return () => unsubscribe();
  }, [openFolder]);

  useEffect(() => {
    return () => {
      queuedFolderRequest.current = null;
      cleanupScanListeners();
    };
  }, [cleanupScanListeners]);

  return { openFile, openFolder };
}
