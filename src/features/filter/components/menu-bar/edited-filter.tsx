import { ListBox, Select } from "@heroui/react";
import { CheckIcon } from "@phosphor-icons/react";

import { useFilterStore } from "../../stores/filter-store";

const options = [
  { key: "all", label: "Any status", value: null },
  { key: "yes", label: "Edited", value: true },
  { key: "no", label: "Unedited", value: false },
];

export function EditedFilter() {
  const setEdited = useFilterStore((state) => state.setEdited);
  const edited = useFilterStore((state) => state.edited);

  return (
    <Select
      aria-label="Filter by edit status"
      className="w-28"
      value={options.find((item) => item.value === edited)?.key}
      variant="secondary"
      onChange={(key) =>
        setEdited(options.find((item) => item.key === key)?.value ?? null)
      }
    >
      <Select.Trigger className="editor-control-surface h-9 min-h-9 rounded-[16px] shadow-none">
        <Select.Value className="text-xs text-zinc-300">
          {edited === null ? "Edit status" : edited ? "Edited" : "Unedited"}
        </Select.Value>
        <Select.Indicator className="text-zinc-400" />
      </Select.Trigger>
      <Select.Popover className="next-photo-menu editor-tooltip min-w-36 rounded-xl p-1">
        <ListBox>
          {options.map((option) => (
            <ListBox.Item
              key={option.key}
              className="rounded-lg px-2 py-1.5 text-xs text-zinc-300 data-[focused=true]:bg-white/[0.07] data-[selected=true]:text-zinc-100"
              id={option.key}
              textValue={option.label}
            >
              {option.label}
              {edited === option.value ? (
                <CheckIcon
                  aria-hidden="true"
                  className="ml-auto"
                  size={14}
                  weight="bold"
                />
              ) : null}
            </ListBox.Item>
          ))}
        </ListBox>
      </Select.Popover>
    </Select>
  );
}
