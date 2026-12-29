import type { WhiteBalance } from "@/types/sidecar";

import { EyedropperIcon } from "@phosphor-icons/react";

import { useSourceWhiteBalance } from "../hooks/use-source-white-balance";
import { WHITE_BALANCE_NAMES } from "../white-balance";

import { WhiteBalanceSlider } from "./white-balance-slider";

import { sourceIsReady } from "@/features/interaction-viewport/store/renderer-source";
import { useWhiteBalancePickerStore } from "@/features/interaction-viewport/store/white-balance-picker-store";
import { useActiveSidecarStore } from "@/features/sidecar/store/active-sidecar-store";
import { useImageStore } from "@/store/image-store";
import { DEFAULT_EDIT_RECIPE } from "@/types/sidecar";

export function WhiteBalanceControls({ active }: { active: boolean }) {
  const selectedPath = useImageStore((s) =>
    active && s.selectedIndex !== null ? s.files[s.selectedIndex]?.path : null,
  );
  const sidecarPath = useActiveSidecarStore((s) => s.imagePath);
  const recipe = useActiveSidecarStore(
    (s) => s.sidecar?.recipe ?? DEFAULT_EDIT_RECIPE,
  );
  const path =
    selectedPath && selectedPath === sidecarPath ? selectedPath : null;
  const source = useSourceWhiteBalance(path, recipe);
  const picker = useWhiteBalancePickerStore();
  const picking = Boolean(path && picker.imagePath === path);
  const selection = recipe.white_balance;
  const mode = selection?.mode ?? source?.mode ?? "as_shot";
  const current = selection?.mode === "custom" ? selection : source;

  function apply(whiteBalance: WhiteBalance) {
    const store = useActiveSidecarStore.getState();
    const files = useImageStore.getState();

    if (
      !path ||
      !source ||
      !sourceIsReady(path) ||
      path !== store.imagePath ||
      !store.sidecar ||
      files.selectedIndex === null ||
      files.files[files.selectedIndex]?.path !== path
    )
      return;
    if (picking) picker.cancel();
    store.setSidecar({
      ...store.sidecar,
      recipe: {
        ...store.sidecar.recipe,
        temperature: 0,
        tint: 0,
        white_balance: whiteBalance,
      },
    });
  }

  function setCustom(axis?: "kelvin" | "tint", value?: number) {
    if (!current) return;
    const live = useActiveSidecarStore.getState().sidecar?.recipe.white_balance;
    const pair = live?.mode === "custom" ? live : current;

    apply({
      mode: "custom",
      kelvin: axis === "kelvin" && value !== undefined ? value : pair.kelvin,
      tint: axis === "tint" && value !== undefined ? value : pair.tint,
    });
  }

  return (
    <>
      <div className="flex items-center gap-2 pb-1 text-xs font-medium text-zinc-300">
        <label className="flex min-w-0 flex-1 items-center justify-between gap-1">
          White balance
          <select
            aria-label="White balance preset"
            className="editor-focus-ring min-w-0 rounded bg-zinc-800 px-1 py-0.5 text-xs"
            disabled={!source}
            value={mode}
            onChange={(event) => {
              const next = event.target.value as WhiteBalance["mode"];

              if (next === "custom") setCustom();
              else apply({ mode: next });
            }}
          >
            {Object.entries(WHITE_BALANCE_NAMES).map(([key, name]) => (
              <option key={key} value={key}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <button
          aria-label="Pick a neutral color"
          aria-pressed={picking}
          className="editor-focus-ring rounded p-1 hover:bg-zinc-700 aria-pressed:bg-zinc-600"
          disabled={!source}
          title="Pick a neutral color"
          type="button"
          onClick={() => {
            if (path) picker.toggle(path);
          }}
        >
          <EyedropperIcon size={15} />
        </button>
      </div>
      {picking && picker.error && (
        <p className="text-xs text-zinc-300" role="status">
          {picker.error}
        </p>
      )}
      <WhiteBalanceSlider
        axis="temperature"
        resetValue={source?.asShotKelvin}
        value={current?.kelvin}
        onChange={(value) => setCustom("kelvin", value)}
      />
      <WhiteBalanceSlider
        axis="tint"
        resetValue={source?.asShotTint}
        value={current?.tint}
        onChange={(value) => setCustom("tint", value)}
      />
    </>
  );
}
