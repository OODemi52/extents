import type { ReactElement } from "react";

import { useMemo, useRef, useState } from "react";
import { Button, Dropdown, Header, InputGroup, Label } from "@heroui/react";
import {
  FileImageIcon,
  FlagIcon,
  FolderSimpleIcon,
  HardDriveIcon,
  MagnifyingGlassIcon,
  PencilSimpleIcon,
  StarIcon,
  XIcon,
  XCircleIcon,
} from "@phosphor-icons/react/dist/ssr";

import { useFilterStore } from "../../stores/filter-store";

import { FilterChip } from "./filter-chip";

import { useImageStore } from "@/store/image-store";
import { FlagValue } from "@/types/file-annotations";

type Chip = {
  key: string;
  label: string;
  description?: string;
  icon: ReactElement;
  onClear: () => void;
};

function formatRatingLabel(operation: "gte" | "lte" | "eq", value: number) {
  const op = operation === "gte" ? "≥" : operation === "lte" ? "≤" : "=";

  return `${op} ${value}`;
}

function formatFlags(flags: FlagValue[]) {
  return flags
    .map((flag) => {
      if (flag === "picked") return "Picked";
      if (flag === "rejected") return "Rejected";

      return "Unflagged";
    })
    .join(", ");
}

export function FilterSearchInput() {
  const input = useRef<HTMLInputElement>(null);
  const [isFocused, setIsFocused] = useState(false);
  const search = useFilterStore((state) => state.search);
  const setSearch = useFilterStore((state) => state.setSearch);
  const rating = useFilterStore((state) => state.rating);
  const setRating = useFilterStore((state) => state.setRating);
  const flags = useFilterStore((state) => state.flags);
  const setFlags = useFilterStore((state) => state.setFlags);
  const edited = useFilterStore((state) => state.edited);
  const setEdited = useFilterStore((state) => state.setEdited);
  const size = useFilterStore((state) => state.size);
  const setSize = useFilterStore((state) => state.setSize);
  const exts = useFilterStore((state) => state.exts);
  const setExts = useFilterStore((state) => state.setExts);
  const clearFilters = useFilterStore((state) => state.clearFilters);

  const currentFolderPath = useImageStore((state) => state.currentFolderPath);
  const currentFolder =
    currentFolderPath?.split(/[\\/]/).filter(Boolean).pop() ?? null;

  const chips: Chip[] = useMemo(() => {
    const list: Chip[] = [];

    if (rating && rating.value > 0) {
      const label = formatRatingLabel(rating.operation, rating.value);

      list.push({
        key: "rating",
        label,
        description: `Rating ${label}`,
        icon: <StarIcon size={14} weight="fill" />,
        onClear: () => setRating(null),
      });
    }

    if (flags.length > 0) {
      list.push({
        key: "flags",
        label:
          flags.length === 1 ? formatFlags(flags) : `${flags.length} flags`,
        description: formatFlags(flags),
        icon: <FlagIcon size={14} weight="duotone" />,
        onClear: () => setFlags([]),
      });
    }

    if (size) {
      const op =
        size.operation === "gte" ? "≥" : size.operation === "lte" ? "≤" : "=";

      list.push({
        key: "size",
        label: `${op} ${size.value.toLocaleString()} B`,
        icon: <HardDriveIcon size={14} weight="duotone" />,
        onClear: () => setSize(null),
      });
    }

    if (exts.length > 0) {
      list.push({
        key: "exts",
        label: exts.join(", ").toUpperCase(),
        icon: <FileImageIcon size={14} weight="duotone" />,
        onClear: () => setExts([]),
      });
    }

    if (edited !== null) {
      list.push({
        key: "edited",
        label: edited ? "Edited" : "Unedited",
        icon: <PencilSimpleIcon size={14} weight="duotone" />,
        onClear: () => setEdited(null),
      });
    }

    return list;
  }, [
    rating,
    setRating,
    flags,
    setFlags,
    size,
    setSize,
    exts,
    setExts,
    edited,
    setEdited,
  ]);

  const showClear = chips.length > 0 || Boolean(search);
  const showFolder = !chips.length && isFocused && currentFolder;
  const visibleChips = chips.slice(0, 2);
  const overflow = chips.slice(visibleChips.length);

  return (
    <InputGroup
      className="editor-control-surface h-10 min-h-10 min-w-0 flex-1 rounded-2xl px-3"
      variant="secondary"
    >
      <InputGroup.Prefix className="min-w-0 max-w-[62%] justify-start gap-1 border-0 p-0">
        {chips.length ? (
          <>
            {visibleChips.map((chip) => (
              <FilterChip
                key={chip.key}
                description={chip.description}
                icon={chip.icon}
                label={chip.label}
                onClear={() => {
                  chip.onClear();
                  input.current?.focus();
                }}
              />
            ))}
            {overflow.length ? (
              <Dropdown>
                <Dropdown.Trigger
                  aria-label={`${overflow.length} more active filters`}
                  className="editor-focus-ring shrink-0 rounded-full px-1.5 py-0.5 text-[11px] font-medium text-zinc-300 hover:bg-white/10"
                >
                  +{overflow.length}
                </Dropdown.Trigger>
                <Dropdown.Popover
                  className="next-photo-menu editor-tooltip min-w-44 rounded-lg p-1"
                  placement="bottom"
                >
                  <Dropdown.Menu aria-label="More active filters">
                    <Dropdown.Section aria-label="Remove a filter">
                      <Header>Remove a filter</Header>
                      {overflow.map(({ key, icon, label, onClear }) => (
                        <Dropdown.Item
                          key={key}
                          shouldCloseOnSelect
                          id={key}
                          textValue={label}
                          onAction={() => {
                            onClear();
                            // The last removal unmounts the trigger. Wait for the menu focus trap to release.
                            if (overflow.length === 1) {
                              requestAnimationFrame(() =>
                                input.current?.focus(),
                              );
                            }
                          }}
                        >
                          {icon}
                          <Label className="max-w-48 truncate">{label}</Label>
                          <XIcon
                            aria-hidden="true"
                            className="ml-auto"
                            size={12}
                          />
                        </Dropdown.Item>
                      ))}
                    </Dropdown.Section>
                  </Dropdown.Menu>
                </Dropdown.Popover>
              </Dropdown>
            ) : null}
          </>
        ) : showFolder ? (
          <FilterChip
            icon={<FolderSimpleIcon size={14} weight="duotone" />}
            label={currentFolder}
          />
        ) : (
          <MagnifyingGlassIcon
            aria-hidden="true"
            className="shrink-0 text-zinc-500"
            size={16}
          />
        )}
      </InputGroup.Prefix>

      <InputGroup.Input
        ref={input}
        aria-label="Search photos"
        className="min-w-[72px] px-2 text-xs text-zinc-100 placeholder:text-zinc-500"
        id="file-search"
        placeholder={
          chips.length || showFolder
            ? "Search"
            : currentFolder
              ? `Search ${currentFolder}`
              : "Search photos"
        }
        value={search}
        onBlur={() => setIsFocused(false)}
        onChange={(event) => setSearch(event.target.value)}
        onFocus={() => setIsFocused(true)}
      />

      {showClear ? (
        <InputGroup.Suffix className="border-0 p-0">
          <Button
            isIconOnly
            aria-label="Clear search and filters"
            className="editor-focus-ring h-7 w-7 min-w-7 rounded-xl bg-transparent text-zinc-500 hover:bg-white/[0.055] hover:text-zinc-200"
            size="sm"
            variant="ghost"
            onMouseDown={(event) => event.preventDefault()}
            onPress={() => {
              clearFilters();
              input.current?.focus();
            }}
          >
            <XCircleIcon size={16} weight="duotone" />
          </Button>
        </InputGroup.Suffix>
      ) : null}
    </InputGroup>
  );
}
