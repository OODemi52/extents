import { memo } from "react";
import { Dropdown, Header, Label, Separator } from "@heroui/react";
import {
  ArrowDownIcon,
  ArrowUpIcon,
  FileImageIcon,
  HardDriveIcon,
  SortAscendingIcon,
  SortDescendingIcon,
  StarIcon,
  TextAaIcon,
} from "@phosphor-icons/react";

import { ControlTooltip } from "./control-tooltip";

import {
  useFilterStore,
  type SortField,
} from "@/features/filter/stores/filter-store";

const SORT_FIELDS = [
  { key: "name", label: "File name", icon: TextAaIcon },
  { key: "size", label: "File size", icon: HardDriveIcon },
  { key: "ext", label: "Extension", icon: FileImageIcon },
  { key: "rating", label: "Rating", icon: StarIcon },
] as const;

function orderLabels(field: SortField) {
  if (field === "rating") return ["Lowest first", "Highest first"];
  if (field === "size") return ["Smallest first", "Largest first"];

  return ["A to Z", "Z to A"];
}

export const CompactSortMenu = memo(function CompactSortMenu() {
  const sort = useFilterStore((state) => state.sort);
  const setSort = useFilterStore((state) => state.setSort);
  const fieldLabel =
    SORT_FIELDS.find(({ key }) => key === sort.field)?.label ?? sort.field;
  const [asc, desc] = orderLabels(sort.field);
  const reverse = sort.direction === "desc";
  const DirectionIcon = reverse ? SortDescendingIcon : SortAscendingIcon;

  return (
    <Dropdown>
      <ControlTooltip
        label={`Sort photos: ${fieldLabel}, ${reverse ? desc : asc}`}
      >
        <Dropdown.Trigger
          aria-label="Sort photos"
          className="next-compact-sort-trigger"
        >
          <DirectionIcon aria-hidden="true" size={20} />
        </Dropdown.Trigger>
      </ControlTooltip>
      <Dropdown.Popover
        className="next-photo-menu editor-tooltip min-w-44 rounded-lg p-1"
        placement="top start"
      >
        <Dropdown.Menu aria-label="Photo sorting">
          <Dropdown.Section
            disallowEmptySelection
            aria-label="Sort by"
            selectedKeys={[sort.field]}
            selectionMode="single"
            onSelectionChange={(keys) => {
              if (keys === "all") return;

              const field = SORT_FIELDS.find(({ key }) => keys.has(key));

              if (field) setSort({ field: field.key });
            }}
          >
            <Header>Sort by</Header>
            {SORT_FIELDS.map(({ key, label, icon: Icon }) => (
              <Dropdown.Item
                key={key}
                id={key}
                shouldCloseOnSelect={false}
                textValue={label}
              >
                <Icon aria-hidden="true" size={16} />
                <Label>{label}</Label>
                <Dropdown.ItemIndicator />
              </Dropdown.Item>
            ))}
          </Dropdown.Section>
          <Separator />
          <Dropdown.Section
            disallowEmptySelection
            aria-label="Sort direction"
            selectedKeys={[sort.direction]}
            selectionMode="single"
            onSelectionChange={(keys) => {
              if (keys === "all") return;
              setSort({ direction: keys.has("desc") ? "desc" : "asc" });
            }}
          >
            <Dropdown.Item id="asc" textValue={asc}>
              <ArrowUpIcon aria-hidden="true" size={16} />
              <Label>{asc}</Label>
              <Dropdown.ItemIndicator />
            </Dropdown.Item>
            <Dropdown.Item id="desc" textValue={desc}>
              <ArrowDownIcon aria-hidden="true" size={16} />
              <Label>{desc}</Label>
              <Dropdown.ItemIndicator />
            </Dropdown.Item>
          </Dropdown.Section>
        </Dropdown.Menu>
      </Dropdown.Popover>
    </Dropdown>
  );
});
