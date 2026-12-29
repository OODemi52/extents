import { useImageTransformStore } from "@/store/transform-store";
import { FIT_IMAGE_TRANSFORM } from "@/types/image-transform";

export function useImageTransform(active = true) {
  const scale = useImageTransformStore((state) =>
    active ? state.scale : FIT_IMAGE_TRANSFORM.scale,
  );
  const offsetX = useImageTransformStore((state) =>
    active ? state.offsetX : FIT_IMAGE_TRANSFORM.offsetX,
  );
  const offsetY = useImageTransformStore((state) =>
    active ? state.offsetY : FIT_IMAGE_TRANSFORM.offsetY,
  );
  const manualSize = useImageTransformStore((state) =>
    active ? state.manualSize : undefined,
  );
  const mode = useImageTransformStore((state) => (active ? state.mode : "fit"));
  const setMode = useImageTransformStore((state) => state.setMode);
  const setTransform = useImageTransformStore((state) => state.setTransform);

  return {
    transform: { scale, offsetX, offsetY, manualSize },
    mode,
    setMode,
    setTransform,
  };
}
