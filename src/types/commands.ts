import type { ViewportSize } from "./image-transform";

import { FileAnnotation, FlagEntry, RatingEntry } from "./file-annotations";
import { ImageExifEntry } from "./exif";
import { HistogramData } from "./histogram";
import {
  DisplayScope,
  DisplayScopeRequest,
  GamutScope,
  GamutScopeRequest,
  InspectionSnapshot,
  WhiteBalanceInspection,
} from "./inspection";
import {
  CaptureInspectionCheckpointArtifactRequest,
  CreateInspectionCheckpointSetRequest,
  InspectionCheckpointArtifact,
  InspectionCheckpoint,
} from "./inspection-checkpoint";
import { TreeNode } from "./file-system";
import { CacheType } from "./settings";
import { EditRecipe, Sidecar, WhiteBalance } from "./sidecar";

/** WebKit's frame and the physical surface it was measured against. */
export type PresentationFrame = {
  surface: [width: number, height: number];
  opening: {
    rect: [left: number, top: number, right: number, bottom: number];
    radius: number;
  } | null;
};

export interface CommandArgs {
  get_display_scope: DisplayScopeRequest & { packed?: boolean };
  get_gamut_scope: GamutScopeRequest & { packed?: boolean };
  get_source_white_balance: { path: string; recipe: EditRecipe };
  set_frame_opening: { frame: PresentationFrame };
  set_clipping_preview: { shadows: boolean; highlights: boolean };
  pick_white_balance: { path: string; x: number; y: number };
  get_home_dir: null;
  get_children_dir_paths: { rootDirPath: string | null; scanLevel: number };
  get_thumbnail: { path: string };
  prefetch_thumbnails: { paths: string[] };
  prepare_preview: { path: string };
  get_histogram: { path: string };
  start_folder_scan: { folderPath: string };
  init_renderer: null;
  resize_surface: { width: number; height: number };
  load_image: {
    path: string;
    sidecar?: Sidecar;
    viewportX: number;
    viewportY: number;
    viewportWidth: number;
    viewportHeight: number;
    frame: PresentationFrame;
    fitScale: number;
  };
  start_full_image_load: { path: string; requestId: number };
  swap_requested_texture: {
    sourcePath: string;
    path: string;
    requestId: number;
  };
  update_viewport: { x: number; y: number; width: number; height: number };
  update_transform: {
    scale: number;
    offsetX: number;
    offsetY: number;
    manualSize: ViewportSize | null;
  };
  render_frame: null;
  should_render_frame: null;
  get_renderer_inspection: null;
  create_inspection_checkpoint_set: {
    request: CreateInspectionCheckpointSetRequest;
  };
  capture_inspection_checkpoint_artifact: {
    request: CaptureInspectionCheckpointArtifactRequest;
  };
  list_inspection_checkpoints: { limit?: number | null };
  list_inspection_checkpoints_for_source: {
    request: {
      sourcePath: string;
      limit?: number | null;
    };
  };
  delete_inspection_checkpoint: { id: number };
  delete_inspection_checkpoints_for_source: {
    request: {
      sourcePath: string;
    };
  };
  delete_all_inspection_checkpoints: null;
  set_render_state: { stateStr: "active" | "idle" | "paused" };
  suspend_renderer_presentation: null;
  resume_renderer_presentation: {
    path: string;
    requestId: number;
    frame: PresentationFrame;
    manualSize: ViewportSize | null;
    x: number;
    y: number;
    width: number;
    height: number;
    scale: number;
    offsetX: number;
    offsetY: number;
  };
  clear_renderer: null;
  set_ratings: { entries: RatingEntry[] };
  set_flags: { entries: FlagEntry[] };
  get_annotations: { paths: string[] };
  get_exif_metadata: { paths: string[] };
  get_cache_size: { cacheType: CacheType };
  clear_cache: { cacheType: CacheType };
  load_sidecar: { path: string };
  save_sidecar: { path: string; sidecar: Sidecar };
  sync_sidecar: { path: string; sidecar: Sidecar };
}

export interface CommandReturn {
  get_display_scope: ArrayBuffer | number[] | DisplayScope | null;
  get_gamut_scope: ArrayBuffer | number[] | GamutScope | null;
  get_source_white_balance: WhiteBalanceInspection | null;
  set_frame_opening: void;
  set_clipping_preview: void;
  pick_white_balance: WhiteBalance;
  get_home_dir: string;
  get_children_dir_paths: TreeNode[];
  get_thumbnail: string;
  prefetch_thumbnails: void;
  prepare_preview: { path: string; width: number; height: number };
  get_histogram: HistogramData;
  start_folder_scan: void;
  init_renderer: void;
  resize_surface: void;
  load_image: number;
  start_full_image_load: {
    profileFallback: boolean;
    dimensions: [width: number, height: number];
  };
  swap_requested_texture: [width: number, height: number];
  update_viewport: void;
  update_transform: void;
  render_frame: void;
  should_render_frame: boolean;
  get_renderer_inspection: InspectionSnapshot | null;
  create_inspection_checkpoint_set: InspectionCheckpoint;
  capture_inspection_checkpoint_artifact: InspectionCheckpointArtifact;
  list_inspection_checkpoints: InspectionCheckpoint[];
  list_inspection_checkpoints_for_source: InspectionCheckpoint[];
  delete_inspection_checkpoint: void;
  delete_inspection_checkpoints_for_source: void;
  delete_all_inspection_checkpoints: void;
  set_render_state: void;
  suspend_renderer_presentation: void;
  resume_renderer_presentation: boolean;
  clear_renderer: void;
  set_ratings: void;
  set_flags: void;
  get_annotations: FileAnnotation[];
  get_exif_metadata: ImageExifEntry[];
  get_cache_size: number;
  clear_cache: void;
  load_sidecar: Sidecar;
  save_sidecar: Sidecar["revision"];
  sync_sidecar: void;
}
