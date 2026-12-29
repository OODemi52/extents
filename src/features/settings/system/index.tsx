import { useFrameMaterial, useSettingsStore } from "../stores/settings-store";

import { CacheSettings } from "./components/cache-settings";

export function SystemTab() {
  const { material, reduced } = useFrameMaterial();
  const setMaterial = useSettingsStore((state) => state.setFrameMaterial);

  return (
    <div className="flex flex-col gap-4">
      <section aria-labelledby="appearance-heading" className="max-w-2xl">
        <h2
          className="text-lg font-semibold text-zinc-100"
          id="appearance-heading"
        >
          Appearance
        </h2>
        <div className="flex items-center justify-between gap-4 py-3">
          <div>
            <div className="text-sm font-medium text-zinc-200" id="frame-label">
              Photo frame
            </div>
            <p
              className="mt-1 text-xs leading-5 text-zinc-400"
              id="frame-description"
            >
              {reduced
                ? "Reduce Transparency is on. The frame stays solid."
                : "Frost lets a hint of the photo’s color show through the frame."}
            </p>
          </div>
          <fieldset
            aria-describedby="frame-description"
            aria-labelledby="frame-label"
            className="flex shrink-0 gap-0.5 rounded-lg bg-zinc-800 p-0.5 disabled:opacity-60"
            disabled={reduced}
          >
            {(["frost", "solid"] as const).map((choice) => (
              <label key={choice}>
                <input
                  checked={material === choice}
                  className="peer sr-only"
                  name="frame-material"
                  type="radio"
                  value={choice}
                  onChange={() => setMaterial(choice)}
                />
                <span className="block min-w-16 cursor-pointer rounded-md px-3 py-1.5 text-center text-xs font-medium text-zinc-300 peer-checked:bg-zinc-600 peer-checked:text-white peer-focus-visible:outline-2 peer-focus-visible:outline-zinc-200 peer-disabled:cursor-default">
                  {choice === "frost" ? "Frost" : "Solid"}
                </span>
              </label>
            ))}
          </fieldset>
        </div>
      </section>
      <CacheSettings />
    </div>
  );
}
