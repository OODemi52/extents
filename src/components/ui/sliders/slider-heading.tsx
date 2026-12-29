import { Input } from "@heroui/react";
import { useEffect, useRef, useState } from "react";

type SliderHeadingProps = {
  label: string;
  value: number;
  minimum: number;
  maximum: number;
  step: number;
  resetValue: number;
  unit?: string;
  disabled?: boolean;
  onChange: (value: number) => void;
  onReset: () => void;
};

export function SliderHeading({
  label,
  value,
  minimum,
  maximum,
  step,
  resetValue,
  unit,
  disabled,
  onChange,
  onReset,
}: SliderHeadingProps) {
  const precision = step >= 1 ? 0 : 2;
  const [draftValue, setDraftValue] = useState("");
  const [isEditingValue, setIsEditingValue] = useState(false);
  const valueInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setIsEditingValue(false);
  }, [value, disabled]);
  useEffect(() => {
    if (isEditingValue) {
      valueInputRef.current?.focus();
      valueInputRef.current?.select();
    }
  }, [isEditingValue]);

  const startEditingValue = () => {
    setDraftValue(value.toFixed(precision));
    setIsEditingValue(true);
  };

  const cancelEditingValue = () => {
    setIsEditingValue(false);
    setDraftValue("");
  };

  const commitDraftValue = () => {
    const normalizedValue = draftValue.trim().replace(",", ".");
    const parsedValue = Number(normalizedValue);

    if (!normalizedValue || !Number.isFinite(parsedValue)) {
      cancelEditingValue();

      return;
    }

    const nextValue =
      Math.round(Math.max(minimum, Math.min(maximum, parsedValue)) / step) *
      step;

    setIsEditingValue(false);
    setDraftValue("");
    if (nextValue !== value) {
      onChange(nextValue);
    }
  };

  const canReset = Math.abs(value - resetValue) >= step / 2;
  const prefix = minimum < 0 && value > 0 ? "+" : "";
  const formatted = disabled
    ? "—"
    : `${prefix}${value.toFixed(precision)}${unit ? ` ${unit}` : ""}`;

  return (
    <div className="slider-heading flex min-h-5 items-center justify-between gap-2">
      <button
        aria-label={`Reset ${label.toLowerCase()}`}
        className={`editor-focus-ring group relative h-5 min-w-0 bg-transparent p-0 text-left text-xs font-medium text-zinc-300 transition-colors ${
          canReset ? "cursor-pointer hover:text-zinc-100" : "cursor-default"
        }`}
        disabled={disabled || !canReset}
        type="button"
        onClick={(event) => {
          event.preventDefault();
          event.stopPropagation();
          onReset();
        }}
      >
        <span
          className={
            canReset
              ? "transition-opacity group-hover:opacity-0 group-focus:opacity-0"
              : undefined
          }
        >
          {label}
        </span>
        {canReset ? (
          <span
            aria-hidden="true"
            className="absolute inset-0 flex items-center opacity-0 transition-opacity group-hover:opacity-100 group-focus:opacity-100"
          >
            Reset
          </span>
        ) : null}
      </button>
      <span className="flex items-center">
        {isEditingValue ? (
          <Input
            ref={valueInputRef}
            aria-label={`Set ${label.toLowerCase()}`}
            className="slider-value-input h-5 w-13 shrink-0 rounded-md border border-transparent bg-white/6 px-1 py-0 text-right text-[11px] font-medium leading-none tabular-nums text-zinc-100 shadow-none focus:bg-white/8"
            inputMode="decimal"
            value={draftValue}
            variant="secondary"
            onBlur={commitDraftValue}
            onChange={(event) => setDraftValue(event.target.value)}
            onDoubleClick={(event) => event.stopPropagation()}
            onFocus={(event) => event.target.select()}
            onKeyDown={(event) => {
              event.stopPropagation();

              if (event.key === "Enter") {
                event.preventDefault();
                commitDraftValue();
              } else if (event.key === "Escape") {
                event.preventDefault();
                cancelEditingValue();
              }
            }}
          />
        ) : (
          <button
            aria-label={`Edit ${label.toLowerCase()} value`}
            className="editor-focus-ring h-5 w-13 shrink-0 cursor-text rounded-md bg-transparent p-0 text-right text-[10px] font-medium leading-none tabular-nums text-zinc-300"
            disabled={disabled}
            type="button"
            onClick={(event) => {
              event.preventDefault();
              event.stopPropagation();
              startEditingValue();
            }}
            onDoubleClick={(event) => {
              event.preventDefault();
              event.stopPropagation();
            }}
          >
            <output className="pointer-events-none block w-full">
              {formatted}
            </output>
          </button>
        )}
      </span>
    </div>
  );
}
