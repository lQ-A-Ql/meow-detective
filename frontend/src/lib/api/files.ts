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
import {
  ExportDeletedRecoveryRequestSchema,
  ExportDeletedRecoveryResponseSchema,
  ListDeletedRecoveriesRequestSchema,
  ListDeletedRecoveriesResponseSchema,
  ReadDeletedRecoveryRangeRequestSchema,
  ReadDeletedRecoveryRangeResponseSchema,
  RunDeletedRecoveryRequestSchema,
  RunDeletedRecoveryResponseSchema,
  SearchDeletedRecoveriesByHashRequestSchema,
  SearchDeletedRecoveriesByHashResponseSchema,
} from '@/gen/proto/meow/recovery/deleted/v1/deleted_pb';
import { recoveryHashSearch, recoveryPage, recoveryRun } from './recovery-codec';
import { jsonByteOffset } from '@/lib/byte-offset';
import { protobufValue } from './protobuf';
import { runReference } from './source-codec';
import {
  ImportDataSourceRequestSchema,
  ImportDataSourceResponseSchema,
  ListLocalDisksRequestSchema,
  ListLocalDisksResponseSchema,
  CancelImportRequestSchema,
  CancelImportResponseSchema,
  SourceKind,
  TargetPlatform,
} from '@/gen/proto/meow/imports/v1/imports_pb';
import type { EvidenceBinding } from '@/gen/proto/meow/evidence/v1/binding_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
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
  StartSearchRequestSchema,
  StartSearchResponseSchema,
  SearchFileRequestSchema,
  SearchStatusResponseSchema,
  CancelSearchResponseSchema,
  SearchMode,
} from '@/gen/proto/meow/preview/hex/v1/hex_pb';
import {
  RegistryPreviewRequestSchema,
  RegistryPreviewResponseSchema,
} from '@/gen/proto/meow/preview/registry/v1/registry_pb';
import * as previewCodec from './preview-codec';
import {
  VolumeRequestSchema,
  CredentialRequestSchema,
  MemoryUnlockRequestSchema,
  VolumeResponseSchema,
  CatalogImportResponseSchema,
  DictionaryStartRequestSchema,
  DictionaryResponseSchema,
  DictionaryOptionalResponseSchema,
  DictionaryCancelResponseSchema,
  DictionaryBackend,
  DictionaryTaskRequestSchema,
} from '@/gen/proto/meow/bitlocker/v1/bitlocker_pb';
import { bitLockerVolume, bitLockerCatalog, bitLockerDictionary } from './bitlocker-codec';

async function bitLockerVolumeCommand(
  command: string,
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    command,
    VolumeRequestSchema,
    { sourceRevision, partitionIndex },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}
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
  const response = await apiClient.requestProto(
    COMMANDS.files.IMPORT_DATA_SOURCE,
    ImportDataSourceRequestSchema,
    {
      clientRequestKey: request.clientRequestKey,
      caseId: request.caseId,
      sourcePath: request.sourcePath,
      sourceKind: {
        auto: SourceKind.AUTO,
        linuxEvidenceSet: SourceKind.LINUX_EVIDENCE_SET,
        localDisk: SourceKind.LOCAL_DISK,
      }[request.sourceKind ?? 'auto'],
      platform: { windows: TargetPlatform.WINDOWS, linux: TargetPlatform.LINUX, android: TargetPlatform.ANDROID }[
        request.platform
      ],
      profile: request.profile,
    },
    ImportDataSourceResponseSchema,
  );
  return runReference(protobufValue(response.result));
}

export async function listLocalDisks(): Promise<LocalDisk[]> {
  const response = await apiClient.requestProto(
    COMMANDS.files.LIST_LOCAL_DISKS,
    ListLocalDisksRequestSchema,
    {},
    ListLocalDisksResponseSchema,
  );
  return protobufValue(response.result).items;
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
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.INSPECT_BITLOCKER_VOLUME, sourceRevision, partitionIndex);
}

export async function unlockBitLockerWithPassword(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  credential: string,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.UNLOCK_BITLOCKER_WITH_PASSWORD,
    CredentialRequestSchema,
    { sourceRevision, partitionIndex, credential },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function unlockBitLockerWithRecoveryPassword(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  credential: string,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.UNLOCK_BITLOCKER_WITH_RECOVERY_PASSWORD,
    CredentialRequestSchema,
    { sourceRevision, partitionIndex, credential },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function unlockBitLockerWithMemoryImage(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  memoryImagePath: string,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.UNLOCK_BITLOCKER_WITH_MEMORY_IMAGE,
    MemoryUnlockRequestSchema,
    { sourceRevision, partitionIndex, memoryImagePath },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function importUnlockedBitLockerCatalog(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerCatalogImport> {
  const response = await apiClient.requestProto(
    COMMANDS.files.IMPORT_UNLOCKED_BITLOCKER_CATALOG,
    VolumeRequestSchema,
    { sourceRevision, partitionIndex },
    CatalogImportResponseSchema,
  );
  return bitLockerCatalog(protobufValue(response.result), sourceRevision);
}

export async function lockBitLockerVolume(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.LOCK_BITLOCKER_VOLUME, sourceRevision, partitionIndex);
}

export async function restorePersistedBitLockerKey(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.RESTORE_PERSISTED_BITLOCKER_KEY, sourceRevision, partitionIndex);
}

export async function forgetPersistedBitLockerKey(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.FORGET_PERSISTED_BITLOCKER_KEY, sourceRevision, partitionIndex);
}

export async function startBitLockerDictionaryAttack(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  dictionaryPath: string,
  backend: BitLockerDictionaryBackend = 'cpu',
): Promise<BitLockerDictionaryAttack> {
  const response = await apiClient.requestProto(
    COMMANDS.files.START_BITLOCKER_DICTIONARY_ATTACK,
    DictionaryStartRequestSchema,
    {
      sourceRevision,
      partitionIndex,
      dictionaryPath,
      backend: backend === 'gpu' ? DictionaryBackend.GPU : DictionaryBackend.CPU,
    },
    DictionaryResponseSchema,
  );
  return bitLockerDictionary(protobufValue(response.result), sourceRevision);
}

export async function getBitLockerDictionaryAttackStatus(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerDictionaryAttack | null> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_BITLOCKER_DICTIONARY_ATTACK_STATUS,
    VolumeRequestSchema,
    { sourceRevision, partitionIndex },
    DictionaryOptionalResponseSchema,
  );
  const value = protobufValue(response.result).value;
  return value ? bitLockerDictionary(value, sourceRevision) : null;
}

export async function cancelBitLockerDictionaryAttack(
  sourceRevision: SourceRevisionRef,
  taskId: string,
): Promise<boolean> {
  const response = await apiClient.requestProto(
    COMMANDS.files.CANCEL_BITLOCKER_DICTIONARY_ATTACK,
    DictionaryTaskRequestSchema,
    { sourceRevision, taskId },
    DictionaryCancelResponseSchema,
  );
  return protobufValue(response.result).cancelled;
}

export async function cancelImport(jobId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.files.CANCEL_IMPORT,
    CancelImportRequestSchema,
    { jobId },
    CancelImportResponseSchema,
  );
  return protobufValue(response.result).requested;
}

export async function startHexSearch(request: HexSearchRequest): Promise<HexSearchStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.START_HEX_SEARCH,
    StartSearchRequestSchema,
    {
      fileRef: request.fileRef,
      mode: request.mode === 'hex' ? SearchMode.HEX : SearchMode.ASCII,
      pattern: request.pattern,
      maxMatches: request.maxMatches,
    },
    StartSearchResponseSchema,
  );
  return previewCodec.hexSearchStatus(protobufValue(response.result));
}

export async function getHexSearchStatus(request: HexSearchFileRequest): Promise<HexSearchStatus | null> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_HEX_SEARCH_STATUS,
    SearchFileRequestSchema,
    { fileRef: request.fileRef },
    SearchStatusResponseSchema,
  );
  const status = protobufValue(response.result).status;
  return status ? previewCodec.hexSearchStatus(status) : null;
}

export async function cancelHexSearch(request: HexSearchFileRequest): Promise<boolean> {
  const response = await apiClient.requestProto(
    COMMANDS.files.CANCEL_HEX_SEARCH,
    SearchFileRequestSchema,
    { fileRef: request.fileRef },
    CancelSearchResponseSchema,
  );
  return protobufValue(response.result).cancelled;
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
  caseId: string,
  dataSourceId: string,
  partitionIndex: number,
  offset = 0n,
  limit = 100,
): Promise<DeletedRecoveryPage> {
  const response = await apiClient.requestProto(
    COMMANDS.files.LIST_DELETED_RECOVERIES,
    ListDeletedRecoveriesRequestSchema,
    { caseId, dataSourceId, partitionIndex, offset, limit },
    ListDeletedRecoveriesResponseSchema,
  );
  return recoveryPage(protobufValue(response.result));
}

export async function runDeletedRecovery(
  caseId: string,
  dataSourceId: string,
  partitionIndex?: number,
): Promise<DeletedRecoveryRun> {
  const response = await apiClient.requestProto(
    COMMANDS.files.RUN_DELETED_RECOVERY,
    RunDeletedRecoveryRequestSchema,
    { caseId, dataSourceId, partitionIndex },
    RunDeletedRecoveryResponseSchema,
  );
  return recoveryRun(protobufValue(response.result));
}

export async function searchDeletedRecoveriesByHash(
  caseId: string,
  dataSourceId: string,
  hash: string,
): Promise<DeletedRecoveryHashSearch> {
  const response = await apiClient.requestProto(
    COMMANDS.files.SEARCH_DELETED_RECOVERIES_BY_HASH,
    SearchDeletedRecoveriesByHashRequestSchema,
    { caseId, dataSourceId, hash },
    SearchDeletedRecoveriesByHashResponseSchema,
  );
  return recoveryHashSearch(protobufValue(response.result));
}

export async function readDeletedRecoveryRange(
  caseId: string,
  dataSourceId: string,
  recoveryId: string,
  offset: bigint,
  length: number,
): Promise<DeletedRecoveryContentRange> {
  const response = await apiClient.requestProto(
    COMMANDS.files.READ_DELETED_RECOVERY_RANGE,
    ReadDeletedRecoveryRangeRequestSchema,
    { caseId, dataSourceId, recoveryId, offset, length },
    ReadDeletedRecoveryRangeResponseSchema,
  );
  return protobufValue(response.result);
}

export async function exportDeletedRecovery(
  caseId: string,
  dataSourceId: string,
  recoveryId: string,
  destinationPath: string,
  overwrite = false,
): Promise<DeletedRecoveryExport> {
  const response = await apiClient.requestProto(
    COMMANDS.files.EXPORT_DELETED_RECOVERY,
    ExportDeletedRecoveryRequestSchema,
    { caseId, dataSourceId, recoveryId, destinationPath, overwrite },
    ExportDeletedRecoveryResponseSchema,
  );
  return protobufValue(response.result);
}
