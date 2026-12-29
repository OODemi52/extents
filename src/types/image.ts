export type FileMetadata = {
  path: string;
  fileName: string;
  width: number | null;
  height: number | null;
  fileSize: number;
  edited: boolean;
  thumbnailPath?: string;
};

export interface ThumbnailProps {
  path: string;
  isSelected: boolean;
  onClick: () => void;
}

export interface FilmstripProps {
  files: FileMetadata[];
  selectedIndex: number | null;
  onSelectImage: (index: number) => void;
}
