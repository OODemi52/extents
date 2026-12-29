import { memo } from "react";
import { InfoIcon, SlidersHorizontalIcon } from "@phosphor-icons/react";

import { ActionButton } from "../components/action-button";

import { useLayoutStore } from "@/store/layout-store";

export const ToolRail = memo(function ToolRail() {
  const layout = useLayoutStore((state) => state.activeLayout);
  const editOpen = useLayoutStore(
    (state) =>
      state.panels.editPanel &&
      !state.panels.infoPanel &&
      !state.sidePanelsHidden,
  );
  const infoOpen = useLayoutStore(
    (state) => state.panels.infoPanel && !state.sidePanelsHidden,
  );
  const togglePanel = useLayoutStore((state) => state.togglePanel);

  return (
    <nav aria-label="Photo tools" className="next-tool-rail next-chrome">
      {layout === "detail" ? (
        <div className="next-tool-target next-tool-target-edit">
          <ActionButton
            active={editOpen}
            label="Adjustments"
            shortcut="E"
            onPress={() => togglePanel("editPanel")}
          >
            <SlidersHorizontalIcon size={20} />
          </ActionButton>
        </div>
      ) : null}
      {layout !== "inspector" ? (
        <div className="next-tool-target next-tool-target-info">
          <ActionButton
            active={infoOpen}
            label="Photo information"
            shortcut="I"
            onPress={() => togglePanel("infoPanel")}
          >
            <InfoIcon size={20} />
          </ActionButton>
        </div>
      ) : null}
    </nav>
  );
});
