import { useImageStore } from "@/store/image-store";

export function selectedPhoto(
  files: ReturnType<typeof useImageStore.getState>,
) {
  if (files.selectedIndex === null) return null;

  return files.files[files.selectedIndex]?.path ?? null;
}

export function isSelected(path: string | null) {
  return Boolean(path && selectedPhoto(useImageStore.getState()) === path);
}
