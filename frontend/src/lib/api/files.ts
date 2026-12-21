import type {
  DocumentPreviewResponse,
  ExtractFileRequest,
  FileChildrenPage,
  FileEntryRow,
  FileExtractionResult,
  FileJumpContext,
  FileRowsPage,
  FileTreeNode,
  ImageMetadata,
  ImagePreviewResponse,
  ImageStegReport,
  MediaUrl,
  NtfsTechnicalFile,
  TextPreviewResponse,
  ViewerHandle,
  ViewerRangeRequest,
  ViewerRangeResponse,
} from '@/types/models';
import { type FileSortDirection, type FileSortKey } from '@/lib/file-sort';
import { jsonByteOffset } from '@/lib/byte-offset';
import { requireFileReference } from '@/lib/evidence-reference';
import type { EvidenceBinding } from '@/gen/proto/meow/evidence/v1/binding_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  ExtractFileRequestSchema,
  ExtractFileResponseSchema,
  GetFileChildrenRequestSchema,
  GetFileChildrenResponseSchema,
  GetFileJumpContextRequestSchema,
  GetFileJumpContextResponseSchema,
  GetFileMetadataRequestSchema,
  GetFileMetadataResponseSchema,
  GetFileRowsRequestSchema,
  GetFileRowsResponseSchema,
  GetFileTreeRequestSchema,
  GetFileTreeResponseSchema,
} from '@/gen/proto/meow/evidence/v1/catalog_pb';
import {
  DocumentPreviewResponseSchema,
  ImagePreviewResponseSchema,
  MediaUrlResponseSchema,
  PreviewSessionRequestSchema,
  TextPreviewRequestSchema,
  TextPreviewResponseSchema,
} from '@/gen/proto/meow/preview/content/v1/content_pb';
import { ImageMetadataResponseSchema } from '@/gen/proto/meow/preview/image/v1/image_pb';
import { TechnicalFileResponseSchema } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';
import { ImageStegResponseSchema } from '@/gen/proto/meow/preview/steg/v1/steg_pb';
import {
  CloseFileHandleRequestSchema,
  CloseFileHandleResponseSchema,
  OpenFileHandleRequestSchema,
  OpenFileHandleResponseSchema,
  ReadFileRangeRequestSchema,
  ReadFileRangeResponseSchema,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';
import {
  catalogChildren,
  catalogJump,
  catalogNode,
  catalogPage,
  catalogRow,
  catalogSortDirection,
  catalogSortKey,
} from './catalog';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import * as previewCodec from './preview-codec';
import { protobufValue } from './protobuf';

export async function getFileTree(caseId: string, showHidden = false) {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_TREE_REQUEST,
    GetFileTreeRequestSchema,
    { caseId, showHidden },
    GetFileTreeResponseSchema,
  );
  return protobufValue(response.result).nodes.map(catalogNode);
}

export async function getFileMetadata(fileRef: EvidenceRef): Promise<FileEntryRow> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_METADATA,
    GetFileMetadataRequestSchema,
    { fileRef: requireFileReference(fileRef) },
    GetFileMetadataResponseSchema,
  );
  return catalogRow(protobufValue(response.result));
}

export async function getFileRows(directoryRef: EvidenceRef, showHidden = false) {
  const rows = await getFileRowsPage(directoryRef, 0, 500, showHidden);
  return rows.rows;
}

export async function getFileRowsPage(
  directoryRef: EvidenceRef,
  offset = 0,
  limit = 500,
  showHidden = false,
  sortKey: FileSortKey = 'name',
  sortDirection: FileSortDirection = 'asc',
): Promise<FileRowsPage> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_ROWS_REQUEST,
    GetFileRowsRequestSchema,
    {
      directoryRef: requireFileReference(directoryRef),
      offset: jsonByteOffset(offset),
      limit,
      showHidden,
      sortKey: catalogSortKey(sortKey),
      sortDirection: catalogSortDirection(sortDirection),
    },
    GetFileRowsResponseSchema,
  );
  return catalogPage(protobufValue(response.result));
}

export async function getFileChildren(directoryRef: EvidenceRef, showHidden = false): Promise<FileTreeNode[]> {
  const page = await getFileChildrenPage(directoryRef, 0, 500, showHidden);
  return page.children;
}

export async function getFileChildrenPage(
  directoryRef: EvidenceRef,
  offset = 0,
  limit = 500,
  showHidden = false,
): Promise<FileChildrenPage> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_CHILDREN_REQUEST,
    GetFileChildrenRequestSchema,
    { directoryRef: requireFileReference(directoryRef), offset: jsonByteOffset(offset), limit, showHidden },
    GetFileChildrenResponseSchema,
  );
  return catalogChildren(protobufValue(response.result));
}

export async function getFileJumpContext(
  fileRef: EvidenceRef,
  options: {
    showHidden?: boolean;
    pageLimit?: number;
    sortKey?: FileSortKey;
    sortDirection?: FileSortDirection;
  } = {},
): Promise<FileJumpContext> {
  const { showHidden = false, pageLimit = 500, sortKey = 'name', sortDirection = 'asc' } = options;
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_JUMP_CONTEXT,
    GetFileJumpContextRequestSchema,
    {
      fileRef: requireFileReference(fileRef),
      showHidden,
      pageLimit,
      sortKey: catalogSortKey(sortKey),
      sortDirection: catalogSortDirection(sortDirection),
    },
    GetFileJumpContextResponseSchema,
  );
  return catalogJump(protobufValue(response.result));
}

export async function openFileHandle(
  fileRef: EvidenceRef,
  expectedSessionBinding?: EvidenceBinding,
): Promise<ViewerHandle> {
  const response = await apiClient.requestProto(
    COMMANDS.files.OPEN_FILE_HANDLE_REQUEST,
    OpenFileHandleRequestSchema,
    { fileRef: requireFileReference(fileRef), expectedSessionBinding },
    OpenFileHandleResponseSchema,
  );
  return protobufValue(response.result);
}

export async function closeFileHandle(handleId: string): Promise<boolean> {
  const response = await apiClient.requestProto(
    COMMANDS.files.CLOSE_FILE_HANDLE,
    CloseFileHandleRequestSchema,
    { handleId },
    CloseFileHandleResponseSchema,
  );
  return protobufValue(response.result).closed;
}

export async function readFileRange(request: ViewerRangeRequest): Promise<ViewerRangeResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.READ_FILE_RANGE,
    ReadFileRangeRequestSchema,
    request,
    ReadFileRangeResponseSchema,
  );
  return protobufValue(response.result);
}

export async function inspectNtfsFile(handleId: string): Promise<NtfsTechnicalFile> {
  const response = await apiClient.requestProto(
    COMMANDS.files.INSPECT_NTFS_FILE,
    PreviewSessionRequestSchema,
    { handleId },
    TechnicalFileResponseSchema,
  );
  return previewCodec.ntfsPreview(protobufValue(response.result));
}

export async function getImageMetadata(handleId: string): Promise<ImageMetadata> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_IMAGE_METADATA,
    PreviewSessionRequestSchema,
    { handleId },
    ImageMetadataResponseSchema,
  );
  return previewCodec.imageMetadata(protobufValue(response.result));
}

/** Read-only statistical steganalysis triage for one PNG/BMP file. */
export async function analyzeImageSteg(handleId: string): Promise<ImageStegReport> {
  const response = await apiClient.requestProto(
    COMMANDS.files.ANALYZE_IMAGE_STEG,
    PreviewSessionRequestSchema,
    { handleId },
    ImageStegResponseSchema,
  );
  return previewCodec.imageSteg(protobufValue(response.result));
}

export async function getTextPreview(handleId: string, maxBytes?: number): Promise<TextPreviewResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_TEXT_PREVIEW,
    TextPreviewRequestSchema,
    { handleId, maxBytes: maxBytes ?? 1024 * 1024 },
    TextPreviewResponseSchema,
  );
  return previewCodec.textPreview(protobufValue(response.result));
}

export async function getImagePreview(handleId: string): Promise<ImagePreviewResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_IMAGE_PREVIEW,
    PreviewSessionRequestSchema,
    { handleId },
    ImagePreviewResponseSchema,
  );
  return previewCodec.imagePreview(protobufValue(response.result));
}

export async function getDocumentPreview(handleId: string): Promise<DocumentPreviewResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_DOCUMENT_PREVIEW,
    PreviewSessionRequestSchema,
    { handleId },
    DocumentPreviewResponseSchema,
  );
  return previewCodec.documentPreview(protobufValue(response.result));
}

export async function getMediaUrl(handleId: string): Promise<MediaUrl> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_MEDIA_URL,
    PreviewSessionRequestSchema,
    { handleId },
    MediaUrlResponseSchema,
  );
  return previewCodec.mediaPreview(protobufValue(response.result));
}

export async function extractFileToPath(request: ExtractFileRequest): Promise<FileExtractionResult> {
  const response = await apiClient.requestProto(
    COMMANDS.files.EXTRACT_FILE,
    ExtractFileRequestSchema,
    {
      operationId: request.operationId,
      fileRef: requireFileReference(request.fileRef),
      destinationPath: request.destinationPath,
      overwrite: request.overwrite,
    },
    ExtractFileResponseSchema,
  );
  const value = protobufValue(response.result);
  return { ...value, fileRef: requireFileReference(value.fileRef) };
}
