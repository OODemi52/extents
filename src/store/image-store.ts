import { create } from "zustand";
import { convertFileSrc } from "@tauri-apps/api/core";

import { FileMetadata } from "../types/image";

import { useImageTransformStore } from "./transform-store";

export type FileCollectionChange = {
  kind: "replace" | "append" | "update";
  previousRevision: number;
  revision: number;
  startIndex: number;
};

interface ImageStore {
  files: FileMetadata[];
  // Metadata queries depend on membership, not on thumbnail or save updates.
  filePaths: string[];
  fileCollectionRevision: number;
  lastFileCollectionChange: FileCollectionChange | null;
  selectedIndex: number | null;
  selectedPaths: Set<string>;
  currentImageData: string | null;
  isLoading: boolean;
  isScrubbing: boolean;
  folderScanError: string | null;

  currentFolderPath: string | null;
  folderList: string[];

  setFiles: (list: FileMetadata[]) => void;
  appendFiles: (list: FileMetadata[]) => void;
  setSelectedIndex: (index: number | null) => void;
  selectSingleByIndex: (index: number) => void;
  toggleSelectionByIndex: (index: number) => void;
  selectRelative: (delta: number) => void;
  selectFirst: () => void;
  selectLast: () => void;
  selectAll: (paths: string[]) => void;
  selectInverse: (paths: string[]) => void;
  deselectAll: () => void;
  setCurrentImageData: (data: string | null) => void;
  setIsLoading: (loading: boolean) => void;
  setIsScrubbing: (scrubbing: boolean) => void;
  setFolderScanError: (error: string | null) => void;
  markEdited: (path: string) => void;
  setThumbnailPath: (originalPath: string, cachePath: string) => void;

  setCurrentFolderPath: (path: string | null) => void;
  setFolderList: (folders: string[]) => void;
}

type ImageSelectionState = Pick<
  ImageStore,
  "files" | "selectedIndex" | "selectedPaths"
>;

type ImageIndexState = Pick<ImageStore, "files" | "selectedIndex">;

const getPathAtIndex = (state: ImageSelectionState, index: number) =>
  state.files[index]?.path ?? null;

const resetTransformIfChanged = (
  state: ImageSelectionState,
  nextIndex: number,
) => {
  if (nextIndex !== state.selectedIndex) {
    useImageTransformStore.getState().resetTransform();
  }
};

function resolveSelection(
  state: ImageSelectionState,
  selectedPaths: Set<string>,
  files = state.files,
) {
  const currentPath =
    state.selectedIndex === null
      ? null
      : getPathAtIndex(state, state.selectedIndex);
  const activePath =
    currentPath && selectedPaths.has(currentPath)
      ? currentPath
      : (selectedPaths.values().next().value ?? null);

  if (activePath !== currentPath)
    useImageTransformStore.getState().resetTransform();
  if (activePath === null) return { selectedIndex: null, selectedPaths };

  const selectedIndex =
    activePath === currentPath && files === state.files
      ? state.selectedIndex
      : files.findIndex((file) => file.path === activePath);

  if (selectedIndex === -1) {
    return { selectedIndex: null, selectedPaths: new Set<string>() };
  }

  return { selectedIndex, selectedPaths };
}

const getRelativeIndex = (state: ImageIndexState, delta: number) => {
  const total = state.files.length;

  if (total === 0 || delta === 0) {
    return null;
  }

  const current =
    state.selectedIndex !== null ? state.selectedIndex : delta > 0 ? -1 : total;
  const next = Math.min(Math.max(current + delta, 0), total - 1);

  if (next === state.selectedIndex) {
    return null;
  }

  return next;
};

export const useImageStore = create<ImageStore>((set, get) => {
  const selectSingleByIndex = (index: number) => {
    set((state) => {
      const path = getPathAtIndex(state, index);

      if (!path) {
        return {};
      }

      const isAlreadySelected =
        state.selectedIndex === index &&
        state.selectedPaths.size === 1 &&
        state.selectedPaths.has(path);

      if (isAlreadySelected) {
        return {};
      }

      resetTransformIfChanged(state, index);

      return { selectedIndex: index, selectedPaths: new Set([path]) };
    });
  };

  const toggleSelectionByIndex = (index: number) => {
    set((state) => {
      const path = getPathAtIndex(state, index);

      if (!path) {
        return {};
      }

      const nextSelected = new Set(state.selectedPaths);

      if (nextSelected.has(path)) {
        nextSelected.delete(path);
      } else {
        nextSelected.add(path);
      }

      return resolveSelection(state, nextSelected);
    });
  };

  const updateFile = (
    path: string,
    patch: { edited: true } | { thumbnailPath: string },
  ) => {
    set((state) => {
      const index = state.files.findIndex((file) => file.path === path);
      const file = state.files[index];

      if (
        !file ||
        ("edited" in patch
          ? file.edited
          : file.thumbnailPath === patch.thumbnailPath)
      ) {
        return state;
      }
      const files = [...state.files];
      const revision = state.fileCollectionRevision + 1;

      files[index] = { ...file, ...patch };

      return {
        files,
        fileCollectionRevision: revision,
        lastFileCollectionChange: {
          kind: "update",
          previousRevision: state.fileCollectionRevision,
          revision,
          startIndex: index,
        },
      };
    });
  };

  return {
    files: [],
    filePaths: [],
    fileCollectionRevision: 0,
    lastFileCollectionChange: null,
    selectedIndex: null,
    selectedPaths: new Set(),
    currentImageData: null,
    isLoading: false,
    isScrubbing: false,
    folderScanError: null,

    currentFolderPath: null,
    folderList: [],

    setFiles: (list) =>
      set((state) => {
        const filePaths = list.map((file) => file.path);
        const nextPaths = new Set(filePaths);
        const nextSelectedPaths = new Set(
          [...state.selectedPaths].filter((path) => nextPaths.has(path)),
        );
        const revision = state.fileCollectionRevision + 1;

        return {
          files: list,
          filePaths,
          fileCollectionRevision: revision,
          lastFileCollectionChange: {
            kind: "replace",
            previousRevision: state.fileCollectionRevision,
            revision,
            startIndex: 0,
          },
          ...resolveSelection(state, nextSelectedPaths, list),
        };
      }),
    appendFiles: (list) => {
      if (!list.length) return;

      set((state) => {
        const revision = state.fileCollectionRevision + 1;

        return {
          files: [...state.files, ...list],
          filePaths: [...state.filePaths, ...list.map((file) => file.path)],
          fileCollectionRevision: revision,
          lastFileCollectionChange: {
            kind: "append",
            previousRevision: state.fileCollectionRevision,
            revision,
            startIndex: state.files.length,
          },
        };
      });
    },
    setSelectedIndex: (index) => {
      if (index === null) get().deselectAll();
      else selectSingleByIndex(index);
    },
    selectSingleByIndex,
    toggleSelectionByIndex,
    selectRelative: (delta: number) => {
      const nextIndex = getRelativeIndex(get(), delta);

      if (nextIndex !== null) {
        selectSingleByIndex(nextIndex);
      }
    },
    selectFirst: () => {
      const { files, selectedIndex } = get();

      if (!files.length || selectedIndex === 0) {
        return;
      }

      selectSingleByIndex(0);
    },
    selectLast: () => {
      const { files, selectedIndex } = get();
      const lastIndex = files.length - 1;

      if (!files.length || selectedIndex === lastIndex) {
        return;
      }

      selectSingleByIndex(lastIndex);
    },
    selectAll: (paths) =>
      set((state) => resolveSelection(state, new Set(paths))),
    selectInverse: (paths) =>
      set((state) =>
        resolveSelection(
          state,
          new Set(paths.filter((path) => !state.selectedPaths.has(path))),
        ),
      ),
    deselectAll: () =>
      set((state) => {
        if (state.selectedIndex === null && state.selectedPaths.size === 0) {
          return {};
        }

        useImageTransformStore.getState().resetTransform();

        return { selectedIndex: null, selectedPaths: new Set() };
      }),
    setCurrentImageData: (data) => set({ currentImageData: data }),
    setIsLoading: (loading) => set({ isLoading: loading }),
    setIsScrubbing: (scrubbing) => set({ isScrubbing: scrubbing }),
    setFolderScanError: (error) => set({ folderScanError: error }),
    markEdited: (path) => updateFile(path, { edited: true }),
    setThumbnailPath: (originalPath, cachePath) =>
      updateFile(originalPath, { thumbnailPath: convertFileSrc(cachePath) }),

    setCurrentFolderPath: (path) => set({ currentFolderPath: path }),
    setFolderList: (folders) => set({ folderList: folders }),
  };
});
