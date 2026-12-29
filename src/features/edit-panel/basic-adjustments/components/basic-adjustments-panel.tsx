import { Accordion } from "@heroui/react";
import { SunDimIcon, PaletteIcon } from "@phosphor-icons/react";

import { WhiteBalanceControls } from "./white-balance-controls";

import { LegacyExposure } from "@/features/sidecar/legacy-exposure";
import { CenteredSlider } from "@/components/ui/sliders/center-slider";
import {
  COLOR_CONTROLS,
  TONAL_CONTROLS,
} from "@/features/edit-panel/basic-adjustments/controls";
import { useBasicAdjustments } from "@/features/edit-panel/basic-adjustments/hooks/use-basic-adjustments";
import { EditPanelSection } from "@/features/edit-panel/components/edit-panel-section";
import { EDIT_PANEL_ACCORDION_PROPS } from "@/features/edit-panel/utils/accordion";

const sections = [
  {
    id: "basic-adjustments",
    title: "Basic Adjustments",
    icon: <SunDimIcon />,
    controls: TONAL_CONTROLS,
    trackColor: "bg-linear-to-r from-zinc-700 to-zinc-500",
  },
  {
    id: "color",
    title: "Color",
    icon: <PaletteIcon />,
    controls: COLOR_CONTROLS,
  },
];

type BasicAdjustmentsPanelProps = {
  active?: boolean;
};

export const BasicAdjustmentsPanel = ({
  active = true,
}: BasicAdjustmentsPanelProps) => {
  const { ready, session, recipe, setAdjustment } = useBasicAdjustments(active);

  return (
    <div
      key={session}
      aria-busy={active && !ready}
      className="adjustments"
      inert={!ready}
    >
      {ready && (
        <LegacyExposure apply={(ev) => setAdjustment("exposure_ev", ev)} />
      )}
      <Accordion
        {...EDIT_PANEL_ACCORDION_PROPS}
        defaultExpandedKeys={["basic-adjustments", "color"]}
      >
        {sections.map((section) => (
          <EditPanelSection
            key={section.id}
            icon={section.icon}
            id={section.id}
            title={section.title}
          >
            {section.id === "color" && <WhiteBalanceControls active={active} />}
            {section.controls.map(
              ({ field, label, range, step, trackColor }) => (
                <CenteredSlider
                  key={field}
                  defaultValue={recipe[field]}
                  label={label}
                  range={range}
                  step={step}
                  trackColor={trackColor ?? section.trackColor}
                  onValueChange={(value) => setAdjustment(field, value)}
                />
              ),
            )}
          </EditPanelSection>
        ))}
      </Accordion>
    </div>
  );
};
