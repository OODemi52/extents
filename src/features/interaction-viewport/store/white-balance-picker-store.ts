import { create } from "zustand";

type PickerState = {
  imagePath: string | null;
  error: string | null;
  session: number;
  toggle: (path: string) => void;
  cancel: () => void;
};

export const useWhiteBalancePickerStore = create<PickerState>((set) => ({
  imagePath: null,
  error: null,
  session: 0,
  toggle: (path) =>
    set((state) => ({
      imagePath: state.imagePath === path ? null : path,
      error: null,
      session: state.session + 1,
    })),
  cancel: () =>
    set((state) => ({
      imagePath: null,
      error: null,
      session: state.session + 1,
    })),
}));
