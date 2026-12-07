import type { MessageInitShape } from '@bufbuild/protobuf';
import type { ReadFileRangeRequestSchema } from '@/gen/proto/meow/viewer/v1/viewer_pb';

export type {
  FileHandle as ViewerHandle,
  FileRange as ViewerRangeResponse,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';
export type ViewerRangeRequest = MessageInitShape<typeof ReadFileRangeRequestSchema>;
import type { FileHandle } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import type { ImagePreview, TextPreview, DocumentPreview } from '@/gen/proto/meow/preview/content/v1/content_pb';
import type {
  MetadataWarning as ProtoMetadataWarning,
  ExifBlock as ProtoExifBlock,
  Segment as ProtoSegment,
  StructureFinding as ProtoFinding,
  StructureHashes as ProtoHashes,
  ImageStructure as ProtoStructure,
} from '@/gen/proto/meow/preview/image/v1/image_pb';
import type {
  Method as ProtoStegMethod,
  Assessment as ProtoStegAssessment,
  Plane as ProtoStegPlane,
} from '@/gen/proto/meow/preview/steg/v1/steg_pb';

export type HexViewerMode = 'full' | 'chunked';

export interface HexLoadedRange {
  start: bigint;
  end: bigint;
}

export interface FileHexViewerState {
  handle: FileHandle;
  mode: HexViewerMode;
  chunkSize: number;
  fileSize: bigint;
  rawBytes: Uint8Array;
  baseOffset: bigint;
  loadedRanges: HexLoadedRange[];
  activeOffset: bigint;
  jumpOffsetInput: string;
  isFullyLoaded: boolean;
  isLoadingMore: boolean;
  hasMoreBefore: boolean;
  hasMoreAfter: boolean;
  error?: string;
}

export interface MediaUrl {
  handleId: string;
  url: string;
  mimeType: string;
  size: bigint;
  canReadRanges: true;
}

export interface MediaPreview extends MediaUrl {
  previewMode: 'protocol';
  previewBytes?: number;
}

export type TextPreviewResponse = Omit<TextPreview, '$typeName' | 'binding' | 'language'> & { language: string | null };

export type ImagePreviewResponse = Omit<ImagePreview, '$typeName' | 'binding'>;

export type ImageMetadataStatus = 'present' | 'absent' | 'unsupported' | 'corrupt' | 'oversized';
export type ImageIssueSeverity = 'info' | 'warning' | 'error';

export type ImageMetadataWarning = Omit<ProtoMetadataWarning, '$typeName' | 'severity'> & {
  severity: ImageIssueSeverity;
};

export type ImageExifBlock = Omit<ProtoExifBlock, '$typeName' | 'warnings'> & {
  warnings?: ImageMetadataWarning[];
};

export type ImageSegment = Omit<ProtoSegment, '$typeName'>;

export type ImageStructureFinding = Omit<ProtoFinding, '$typeName' | 'severity'> & {
  severity: ImageIssueSeverity;
};

export type ImageStructureHashes = Omit<ProtoHashes, '$typeName'>;

export type ImageStructure = Omit<ProtoStructure, '$typeName' | 'segments' | 'findings' | 'hashes'> & {
  segments?: ImageSegment[];
  findings?: ImageStructureFinding[];
  hashes: ImageStructureHashes;
};

export type ImageMetadata = Omit<
  import('@/gen/proto/meow/preview/image/v1/image_pb').ImageMetadata,
  '$typeName' | 'binding' | 'status' | 'warnings' | 'exifBlocks' | 'structure'
> & {
  status: ImageMetadataStatus;
  format?: string;
  width?: number;
  height?: number;
  orientation?: number;
  make?: string;
  model?: string;
  software?: string;
  dateTimeOriginal?: string;
  createDate?: string;
  modifyDate?: string;
  lensModel?: string;
  latitude?: number;
  longitude?: number;
  altitude?: number;
  gpsDateTime?: string;
  warnings?: ImageMetadataWarning[];
  exifBlocks?: ImageExifBlock[];
  structure?: ImageStructure;
};

export type ImageStegStatus = 'completed' | 'unsupported' | 'oversized' | 'corrupt';
export type ImageStegBand = 'low' | 'medium' | 'high' | 'inconclusive';
export type ImageStegMethodKind = 'chiSquare' | 'rs' | 'spa';

export type ImageStegMethod = Omit<ProtoStegMethod, '$typeName' | 'method'> & {
  method: ImageStegMethodKind;
};

export type ImageStegAssessment = Omit<ProtoStegAssessment, '$typeName' | 'band' | 'methods'> & {
  band: ImageStegBand;
  methods?: ImageStegMethod[];
};

export type ImageStegPlane = Omit<ProtoStegPlane, '$typeName' | 'assessment'> & {
  assessment?: ImageStegAssessment;
};

export interface ImageStegBlock {
  x: number;
  y: number;
  width: number;
  height: number;
  plane: string;
  /** Suspicion score in points from 0 to 100. */
  score: number;
  band: ImageStegBand;
  methodsUsed: number;
}

export interface ImageStegWarning {
  code: string;
  severity: ImageIssueSeverity;
  message: string;
}

export interface ImageStegReport {
  status: ImageStegStatus;
  format?: string;
  width?: number;
  height?: number;
  reason?: string;
  global?: ImageStegAssessment;
  dominantPlane?: string;
  planes?: ImageStegPlane[];
  blocks?: ImageStegBlock[];
  blocksScored: number;
  blocksTotal: number;
  warnings?: ImageStegWarning[];
}

export type DocumentTable = Omit<import('@/gen/proto/meow/preview/content/v1/content_pb').DocumentTable, '$typeName'>;

export type DocumentSection = Omit<
  import('@/gen/proto/meow/preview/content/v1/content_pb').DocumentSection,
  '$typeName' | 'table'
> & {
  title: string;
  lines: string[];
  table?: DocumentTable;
};

export type DocumentPreviewResponse = Omit<DocumentPreview, '$typeName' | 'binding'>;
