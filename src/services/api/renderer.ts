import type { CommandArgs } from "@/types/commands";

import { invokeTauri } from "./_client";
import {
  canPackScopes,
  decodeDisplayScope,
  decodeGamutScope,
} from "./scope-packet";

export type RenderState = CommandArgs["set_render_state"]["stateStr"];

export const initRenderer = () => invokeTauri("init_renderer", null);

export const setRenderState = (args: CommandArgs["set_render_state"]) =>
  invokeTauri("set_render_state", args);

export const suspendPresentation = () =>
  invokeTauri("suspend_renderer_presentation", null);

export const resumePresentation = (
  args: CommandArgs["resume_renderer_presentation"],
) => invokeTauri("resume_renderer_presentation", args);

export const syncViewport = (args: CommandArgs["update_viewport"]) =>
  invokeTauri("update_viewport", args);

export const loadImage = (args: CommandArgs["load_image"]) =>
  invokeTauri("load_image", args);

export const startFullImageLoad = (
  args: CommandArgs["start_full_image_load"],
) => invokeTauri("start_full_image_load", args);

export const swapRequestedTexture = (
  args: CommandArgs["swap_requested_texture"],
) => invokeTauri("swap_requested_texture", args);

export const updateTransform = (args: CommandArgs["update_transform"]) =>
  invokeTauri("update_transform", args);

export const resizeSurface = (args: CommandArgs["resize_surface"]) =>
  invokeTauri("resize_surface", args);

export const prefetch = (args: CommandArgs["prefetch_thumbnails"]) =>
  invokeTauri("prefetch_thumbnails", args);

export const renderFrame = () => invokeTauri("render_frame", null);

export const shouldRenderFrame = () => invokeTauri("should_render_frame", null);

export const getInspection = () => invokeTauri("get_renderer_inspection", null);

export const getGamutScope = async (args: CommandArgs["get_gamut_scope"]) =>
  decodeGamutScope(
    await invokeTauri("get_gamut_scope", { ...args, packed: canPackScopes() }),
  );

export const getDisplayScope = async (args: CommandArgs["get_display_scope"]) =>
  decodeDisplayScope(
    await invokeTauri("get_display_scope", {
      ...args,
      packed: canPackScopes(),
    }),
  );

export const getSourceWhiteBalance = (
  args: CommandArgs["get_source_white_balance"],
) => invokeTauri("get_source_white_balance", args);

export const pickWhiteBalance = (args: CommandArgs["pick_white_balance"]) =>
  invokeTauri("pick_white_balance", args);

export const setFrameOpening = (args: CommandArgs["set_frame_opening"]) =>
  invokeTauri("set_frame_opening", args);

export const setClippingPreview = (args: CommandArgs["set_clipping_preview"]) =>
  invokeTauri("set_clipping_preview", args);

export const clearRenderer = () => invokeTauri("clear_renderer", null);
