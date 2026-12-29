import type { PipelineInspection } from "@/types/inspection";

import { InspectorRow } from "../shared/inspector-row";
import { InspectorSection } from "../shared/inspector-section";

import { formatEv } from "@/lib/formatters";
import { WHITE_BALANCE_NAMES } from "@/features/edit-panel/basic-adjustments/white-balance";

export const PipelineInspectionSection = ({
  pipeline,
}: {
  pipeline: PipelineInspection | null;
}) => (
  <InspectorSection title="Pipeline">
    <InspectorRow
      label="Process Version"
      value={pipeline?.processVersion?.toString() ?? "-"}
    />
    <InspectorRow
      label="Development"
      value={pipeline?.developmentSource ?? "-"}
    />
    <InspectorRow
      label="Display Intent"
      value={pipeline?.displayIntent ?? "-"}
    />
    <InspectorRow
      label="Base Exposure"
      value={formatEv(pipeline?.baseExposureEv)}
    />
    <InspectorRow
      label="User Exposure"
      value={formatEv(pipeline?.userExposureEv)}
    />
    {pipeline?.whiteBalance && (
      <InspectorRow
        label="White balance"
        value={`${WHITE_BALANCE_NAMES[pipeline.whiteBalance.mode]}, ${Math.round(pipeline.whiteBalance.kelvin)} K, Tint ${Math.round(pipeline.whiteBalance.tint)}`}
      />
    )}
    {pipeline?.cameraWhiteBalance && (
      <InspectorRow
        label="Applied WB (RGB)"
        value={pipeline.cameraWhiteBalance
          .map((gain) => gain.toFixed(4))
          .join(" / ")}
      />
    )}
  </InspectorSection>
);
