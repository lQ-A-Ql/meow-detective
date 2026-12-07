import {
  FileChildrenPage,
  FileJumpContext,
  FileRowsPage,
  FileTreeNode,
  DeletedRecoveryContentRange,
  DeletedRecoveryExport,
  DeletedRecoveryHashSearch,
  DeletedRecoveryPage,
  DeletedRecoveryRun,
  DocumentPreviewResponse,
  ImagePreviewResponse,
  ImportDataSourceRequest,
  LocalDisk,
  MediaUrl,
  TextPreviewResponse,
  ViewerHandle,
  ViewerRangeRequest,
  BitLockerCatalogImport,
  BitLockerDictionaryAttack,
  BitLockerDictionaryBackend,
  BitLockerVolumeStatus,
  ExtractFileRequest,
  FileExtractionResult,
  NtfsTechnicalFile,
  ImageMetadata,
  ImageStegReport,
  RegistryBrowserKey,
  HexSearchFileRequest,
  HexSearchRequest,
  HexSearchStatus,
} from '@/types/models';
import { type FileSortKey, type FileSortDirection } from '@/lib/file-sort';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import { jsonByteOffset } from '@/lib/byte-offset';
import { protobufValue } from './protobuf';
import type { EvidenceBinding } from '@/gen/proto/meow/evidence/v1/binding_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  PreviewSessionRequestSchema,
  TextPreviewRequestSchema,
  TextPreviewResponseSchema,
  ImagePreviewResponseSchema,
  DocumentPreviewResponseSchema,
  MediaUrlResponseSchema,
} from '@/gen/proto/meow/preview/content/v1/content_pb';
import { ImageMetadataResponseSchema } from '@/gen/proto/meow/preview/image/v1/image_pb';
import { ImageStegResponseSchema } from '@/gen/proto/meow/preview/steg/v1/steg_pb';
import { TechnicalFileResponseSchema } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';
import {
  RegistryPreviewRequestSchema,
  RegistryPreviewResponseSchema,
} from '@/gen/proto/meow/preview/registry/v1/registry_pb';
import * as previewCodec from './preview-codec';
import { requireFileReference } from '@/lib/evidence-reference';
import {
  GetFileTreeRequestSchema,
  GetFileTreeResponseSchema,
  GetFileChildrenRequestSchema,
  GetFileChildrenResponseSchema,
  GetFileRowsRequestSchema,
  GetFileRowsResponseSchema,
  GetFileMetadataRequestSchema,
  GetFileMetadataResponseSchema,
  GetFileJumpContextRequestSchema,
  GetFileJumpContextResponseSchema,
  ExtractFileRequestSchema,
  ExtractFileResponseSchema,
} from '@/gen/proto/meow/evidence/v1/catalog_pb';
import {
  catalogRow,
  catalogNode,
  catalogChildren,
  catalogPage,
  catalogJump,
  catalogSortKey,
  catalogSortDirection,
} from './catalog';
import {
  OpenFileHandleRequestSchema,
  OpenFileHandleResponseSchema,
  ReadFileRangeRequestSchema,
  ReadFileRangeResponseSchema,
  CloseFileHandleRequestSchema,
  CloseFileHandleResponseSchema,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';

export async function getFileTree(showHidden = false) {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_TREE_REQUEST,
    GetFileTreeRequestSchema,
    { showHidden },
    GetFileTreeResponseSchema,
  );
  return protobufValue(response.result).nodes.map(catalogNode);
}

export async function getFileMetadata(fileId: string): Promise<import('@/types/models').FileEntryRow> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_METADATA,
    GetFileMetadataRequestSchema,
    { fileId },
    GetFileMetadataResponseSchema,
  );
  return catalogRow(protobufValue(response.result));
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

export async function browseRegistryKey(handleId: string, keyPath = ''): Promise<RegistryBrowserKey> {
  const response = await apiClient.requestProto(
    COMMANDS.files.BROWSE_REGISTRY_KEY,
    RegistryPreviewRequestSchema,
    { handleId, keyPath },
    RegistryPreviewResponseSchema,
  );
  return previewCodec.registryPreview(protobufValue(response.result));
}

export async function getFileRows(parentId?: string, showHidden = false) {
  const rows = await getFileRowsPage(parentId, 0, 500, showHidden);
  return rows.rows;
}

export async function getFileRowsPage(
  parentId?: string,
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
      parentId,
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

export async function importDataSource(
  request: ImportDataSourceRequest,
): Promise<import('@/types/structureRun').StructureRunSubmissionResult> {
  return apiClient.request(COMMANDS.files.IMPORT_DATA_SOURCE, { request });
}

export async function listLocalDisks(): Promise<LocalDisk[]> {
  return apiClient.request<LocalDisk[]>(COMMANDS.files.LIST_LOCAL_DISKS, {});
}

export async function getFileChildren(parentId: string, showHidden = false): Promise<FileTreeNode[]> {
  const page = await getFileChildrenPage(parentId, 0, 500, showHidden);
  return page.children;
}

export async function getFileChildrenPage(
  parentId: string,
  offset = 0,
  limit = 500,
  showHidden = false,
): Promise<FileChildrenPage> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_FILE_CHILDREN_REQUEST,
    GetFileChildrenRequestSchema,
    { parentId, offset: jsonByteOffset(offset), limit, showHidden },
    GetFileChildrenResponseSchema,
  );
  return catalogChildren(protobufValue(response.result));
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

export async function readFileRange(
  request: ViewerRangeRequest,
): Promise<import('@/types/models').ViewerRangeResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.READ_FILE_RANGE,
    ReadFileRangeRequestSchema,
    request,
    ReadFileRangeResponseSchema,
  );
  return protobufValue(response.result);
}

export async function inspectBitLockerVolume(
  dataSourceId: string,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.INSPECT_BITLOCKER_VOLUME, {
    dataSourceId,
    partitionIndex,
  });
}

export async function unlockBitLockerWithPassword(
  dataSourceId: string,
  partitionIndex: number,
  credential: string,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.UNLOCK_BITLOCKER_WITH_PASSWORD, {
    dataSourceId,
    partitionIndex,
    credential,
  });
}

export async function unlockBitLockerWithRecoveryPassword(
  dataSourceId: string,
  partitionIndex: number,
  credential: string,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.UNLOCK_BITLOCKER_WITH_RECOVERY_PASSWORD, {
    dataSourceId,
    partitionIndex,
    credential,
  });
}

export async function unlockBitLockerWithMemoryImage(
  dataSourceId: string,
  partitionIndex: number,
  memoryImagePath: string,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.UNLOCK_BITLOCKER_WITH_MEMORY_IMAGE, {
    dataSourceId,
    partitionIndex,
    memoryImagePath,
  });
}

export async function importUnlockedBitLockerCatalog(
  dataSourceId: string,
  partitionIndex: number,
): Promise<BitLockerCatalogImport> {
  return apiClient.request(COMMANDS.files.IMPORT_UNLOCKED_BITLOCKER_CATALOG, {
    dataSourceId,
    partitionIndex,
  });
}

export async function lockBitLockerVolume(
  dataSourceId: string,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.LOCK_BITLOCKER_VOLUME, {
    dataSourceId,
    partitionIndex,
  });
}

export async function restorePersistedBitLockerKey(
  dataSourceId: string,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.RESTORE_PERSISTED_BITLOCKER_KEY, {
    dataSourceId,
    partitionIndex,
  });
}

export async function forgetPersistedBitLockerKey(
  dataSourceId: string,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return apiClient.request(COMMANDS.files.FORGET_PERSISTED_BITLOCKER_KEY, {
    dataSourceId,
    partitionIndex,
  });
}

export async function startBitLockerDictionaryAttack(
  dataSourceId: string,
  partitionIndex: number,
  dictionaryPath: string,
  backend: BitLockerDictionaryBackend = 'cpu',
): Promise<BitLockerDictionaryAttack> {
  return apiClient.request(COMMANDS.files.START_BITLOCKER_DICTIONARY_ATTACK, {
    dataSourceId,
    partitionIndex,
    dictionaryPath,
    backend,
  });
}

export async function getBitLockerDictionaryAttackStatus(
  dataSourceId: string,
  partitionIndex: number,
): Promise<BitLockerDictionaryAttack | null> {
  return apiClient.request(COMMANDS.files.GET_BITLOCKER_DICTIONARY_ATTACK_STATUS, {
    dataSourceId,
    partitionIndex,
  });
}

export async function cancelBitLockerDictionaryAttack(dataSourceId: string, partitionIndex: number): Promise<boolean> {
  return apiClient.request(COMMANDS.files.CANCEL_BITLOCKER_DICTIONARY_ATTACK, {
    dataSourceId,
    partitionIndex,
  });
}

export async function cancelImport(jobId: string) {
  return apiClient.request(COMMANDS.files.CANCEL_IMPORT, { jobId });
}

export async function startHexSearch(request: HexSearchRequest): Promise<HexSearchStatus> {
  return apiClient.request(COMMANDS.files.START_HEX_SEARCH, { request });
}

export async function getHexSearchStatus(request: HexSearchFileRequest): Promise<HexSearchStatus | null> {
  return apiClient.request(COMMANDS.files.GET_HEX_SEARCH_STATUS, { request });
}

export async function cancelHexSearch(request: HexSearchFileRequest): Promise<boolean> {
  return apiClient.request(COMMANDS.files.CANCEL_HEX_SEARCH, { request });
}

/**
 * Get text preview for a file.
 * Returns text content with encoding detection.
 */
export async function getTextPreview(handleId: string, maxBytes?: number): Promise<TextPreviewResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_TEXT_PREVIEW,
    TextPreviewRequestSchema,
    { handleId, maxBytes: maxBytes ?? 1024 * 1024 },
    TextPreviewResponseSchema,
  );
  return previewCodec.textPreview(protobufValue(response.result));
}

/**
 * Get image preview for a file.
 * Returns base64-encoded image data.
 */
export async function getImagePreview(handleId: string): Promise<ImagePreviewResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_IMAGE_PREVIEW,
    PreviewSessionRequestSchema,
    { handleId },
    ImagePreviewResponseSchema,
  );
  return previewCodec.imagePreview(protobufValue(response.result));
}

/**
 * Get a structured document preview (PDF, Office Open XML, SQLite).
 * Returns bounded text sections extracted from the document.
 */
export async function getDocumentPreview(handleId: string): Promise<DocumentPreviewResponse> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_DOCUMENT_PREVIEW,
    PreviewSessionRequestSchema,
    { handleId },
    DocumentPreviewResponseSchema,
  );
  return previewCodec.documentPreview(protobufValue(response.result));
}

/**
 * Get media URL for video/audio playback.
 * Returns an opaque media handle and, for small media only, an inline data URL.
 */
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
  return protobufValue(response.result);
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

export async function listDeletedRecoveries(
  dataSourceId: string,
  partitionIndex: number,
  offset = 0,
  limit = 100,
): Promise<DeletedRecoveryPage> {
  return apiClient.request<DeletedRecoveryPage>(COMMANDS.files.LIST_DELETED_RECOVERIES, {
    request: { dataSourceId, partitionIndex, offset, limit },
  });
}

export async function runDeletedRecovery(dataSourceId: string, partitionIndex?: number): Promise<DeletedRecoveryRun> {
  return apiClient.request<DeletedRecoveryRun>(COMMANDS.files.RUN_DELETED_RECOVERY, {
    request: { dataSourceId, partitionIndex: partitionIndex ?? null },
  });
}

export async function searchDeletedRecoveriesByHash(
  dataSourceId: string,
  hash: string,
): Promise<DeletedRecoveryHashSearch> {
  return apiClient.request<DeletedRecoveryHashSearch>(COMMANDS.files.SEARCH_DELETED_RECOVERIES_BY_HASH, {
    request: { dataSourceId, hash },
  });
}

export async function readDeletedRecoveryRange(
  dataSourceId: string,
  recoveryId: string,
  offset: number,
  length: number,
): Promise<DeletedRecoveryContentRange> {
  return apiClient.request<DeletedRecoveryContentRange>(COMMANDS.files.READ_DELETED_RECOVERY_RANGE, {
    request: { dataSourceId, recoveryId, offset, length },
  });
}

export async function exportDeletedRecovery(
  dataSourceId: string,
  recoveryId: string,
  destinationPath: string,
  overwrite = false,
): Promise<DeletedRecoveryExport> {
  return apiClient.request<DeletedRecoveryExport>(COMMANDS.files.EXPORT_DELETED_RECOVERY, {
    request: { dataSourceId, recoveryId, destinationPath, overwrite },
  });
}
