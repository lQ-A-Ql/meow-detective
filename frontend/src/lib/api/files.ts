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
import {
  OpenFileHandleRequestSchema,
  OpenFileHandleResponseSchema,
  ReadFileRangeRequestSchema,
  ReadFileRangeResponseSchema,
  CloseFileHandleRequestSchema,
  CloseFileHandleResponseSchema,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';

export async function getFileTree(showHidden = false) {
  return apiClient.request<FileTreeNode[]>(COMMANDS.files.GET_FILE_TREE_REQUEST, { request: { showHidden } });
}

export async function inspectNtfsFile(fileId: string): Promise<NtfsTechnicalFile> {
  return apiClient.request<NtfsTechnicalFile>(COMMANDS.files.INSPECT_NTFS_FILE, { fileId });
}

export async function getImageMetadata(fileId: string): Promise<ImageMetadata> {
  return apiClient.request<ImageMetadata>(COMMANDS.files.GET_IMAGE_METADATA, { fileId });
}

/** Read-only statistical steganalysis triage for one PNG/BMP file. */
export async function analyzeImageSteg(fileId: string): Promise<ImageStegReport> {
  return apiClient.request<ImageStegReport>(COMMANDS.files.ANALYZE_IMAGE_STEG, { fileId });
}

export async function browseRegistryKey(fileId: string, keyPath = ''): Promise<RegistryBrowserKey> {
  return apiClient.request<RegistryBrowserKey>(COMMANDS.files.BROWSE_REGISTRY_KEY, { fileId, keyPath });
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
  return apiClient.request<FileRowsPage>(COMMANDS.files.GET_FILE_ROWS_REQUEST, {
    request: {
      parentId: parentId ?? null,
      offset,
      limit,
      showHidden,
      sortKey,
      sortDirection,
    },
  });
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
  return apiClient.request<FileChildrenPage>(COMMANDS.files.GET_FILE_CHILDREN_REQUEST, {
    request: { parentId, offset, limit, showHidden },
  });
}

export async function openFileHandle(fileId: string, expectedBinding?: EvidenceBinding): Promise<ViewerHandle> {
  const response = await apiClient.requestProto(
    COMMANDS.files.OPEN_FILE_HANDLE_REQUEST,
    OpenFileHandleRequestSchema,
    { fileId, expectedBinding },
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
export async function getTextPreview(fileId: string, maxBytes?: number): Promise<TextPreviewResponse> {
  return apiClient.request(COMMANDS.files.GET_TEXT_PREVIEW, { fileId, maxBytes: maxBytes ?? 1024 * 1024 });
}

/**
 * Get image preview for a file.
 * Returns base64-encoded image data.
 */
export async function getImagePreview(fileId: string): Promise<ImagePreviewResponse> {
  return apiClient.request(COMMANDS.files.GET_IMAGE_PREVIEW, { fileId });
}

/**
 * Get a structured document preview (PDF, Office Open XML, SQLite).
 * Returns bounded text sections extracted from the document.
 */
export async function getDocumentPreview(fileId: string): Promise<DocumentPreviewResponse> {
  return apiClient.request(COMMANDS.files.GET_DOCUMENT_PREVIEW, { fileId });
}

/**
 * Get media URL for video/audio playback.
 * Returns an opaque media handle and, for small media only, an inline data URL.
 */
export async function getMediaUrl(fileId: string): Promise<MediaUrl> {
  const media = await apiClient.request<Omit<MediaUrl, 'size'> & { size: number }>(COMMANDS.files.GET_MEDIA_URL, {
    fileId,
  });
  return { ...media, size: jsonByteOffset(media.size) };
}

export async function extractFileToPath(request: ExtractFileRequest): Promise<FileExtractionResult> {
  return apiClient.request<FileExtractionResult>(COMMANDS.files.EXTRACT_FILE, { request });
}

export async function getFileJumpContext(
  fileId: string,
  options: {
    showHidden?: boolean;
    pageLimit?: number;
    sortKey?: FileSortKey;
    sortDirection?: FileSortDirection;
  } = {},
): Promise<FileJumpContext> {
  const { showHidden = false, pageLimit = 500, sortKey = 'name', sortDirection = 'asc' } = options;
  return apiClient.request<FileJumpContext>(COMMANDS.files.GET_FILE_JUMP_CONTEXT, {
    request: { fileId, showHidden, pageLimit, sortKey, sortDirection },
  });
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
