import { beforeEach, describe, expect, it, vi } from 'vitest';
import { apiClient } from '@/lib/api/client';
import { COMMANDS } from '@/lib/api/commands';
import { create } from '@bufbuild/protobuf';
import { fileReferenceMessage } from '../../support/file-reference-message';
import {
  GetFileTreeRequestSchema, GetFileTreeResponseSchema, GetFileRowsRequestSchema, GetFileRowsResponseSchema,
  GetFileChildrenRequestSchema, GetFileChildrenResponseSchema, GetFileJumpContextRequestSchema, GetFileJumpContextResponseSchema,
  FileSortKey, FileSortDirection,
} from '@/gen/proto/meow/evidence/v1/catalog_pb';

function jumpResponse(fileId: string) {
  const row = { id: fileId, entryType: 'file', evidenceRef: fileReferenceMessage(fileId) };
  return create(GetFileJumpContextResponseSchema, {
    result: { case: 'value', value: { target: row, directory: { ...row, entryType: 'directory' } } },
  });
}
import {
  OpenFileHandleRequestSchema,
  OpenFileHandleResponseSchema,
  CloseFileHandleRequestSchema,
  CloseFileHandleResponseSchema,
  ReadFileRangeRequestSchema,
  ReadFileRangeResponseSchema,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';
import {
  cancelImport,
  cancelBitLockerDictionaryAttack,
  getFileChildrenPage,
  getBitLockerDictionaryAttackStatus,
  getFileJumpContext,
  getFileRowsPage,
  getFileTree,
  getImagePreview,
  getImageMetadata,
  analyzeImageSteg,
  getMediaUrl,
  getTextPreview,
  exportDeletedRecovery,
  importDataSource,
  listDeletedRecoveries,
  openFileHandle,
  closeFileHandle,
  readDeletedRecoveryRange,
  readFileRange,
  runDeletedRecovery,
  importUnlockedBitLockerCatalog,
  inspectBitLockerVolume,
  forgetPersistedBitLockerKey,
  lockBitLockerVolume,
  restorePersistedBitLockerKey,
  startBitLockerDictionaryAttack,
  unlockBitLockerWithPassword,
  unlockBitLockerWithRecoveryPassword,
  unlockBitLockerWithMemoryImage,
} from '@/lib/api/files';

vi.mock('@/lib/api/client', () => ({
  apiClient: {
    request: vi.fn(),
    requestProto: vi.fn(),
  },
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({
  save: vi.fn(),
}));

const requestMock = vi.mocked(apiClient.request);
const protoMock = vi.mocked(apiClient.requestProto);

describe('files API', () => {
  beforeEach(() => {
    requestMock.mockReset();
    protoMock.mockReset();
  });

  it('getFileTree sends showHidden in request', async () => {
    protoMock.mockResolvedValueOnce(create(GetFileTreeResponseSchema, { result: { case: 'value', value: {} } }));
    await getFileTree(true);
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_TREE_REQUEST, GetFileTreeRequestSchema,
      { showHidden: true }, GetFileTreeResponseSchema);
  });

  it('getFileTree defaults showHidden to false', async () => {
    protoMock.mockResolvedValueOnce(create(GetFileTreeResponseSchema, { result: { case: 'value', value: {} } }));
    await getFileTree();
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_TREE_REQUEST, GetFileTreeRequestSchema,
      { showHidden: false }, GetFileTreeResponseSchema);
  });

  it('getFileRowsPage sends all paging parameters', async () => {
    protoMock.mockResolvedValueOnce(create(GetFileRowsResponseSchema, { result: { case: 'value', value: {} } }));
    await getFileRowsPage('parent-1', 10, 20, true, 'size', 'desc');
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_ROWS_REQUEST, GetFileRowsRequestSchema, {
        parentId: 'parent-1',
        offset: 10n,
        limit: 20,
        showHidden: true,
        sortKey: FileSortKey.SIZE,
        sortDirection: FileSortDirection.DESC,
    }, GetFileRowsResponseSchema);
  });

  it('getFileRowsPage preserves an absent parent', async () => {
    protoMock.mockResolvedValueOnce(create(GetFileRowsResponseSchema, { result: { case: 'value', value: {} } }));
    await getFileRowsPage();
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_ROWS_REQUEST, GetFileRowsRequestSchema, {
        parentId: undefined,
        offset: 0n,
        limit: 500,
        showHidden: false,
        sortKey: FileSortKey.NAME,
        sortDirection: FileSortDirection.ASC,
    }, GetFileRowsResponseSchema);
  });

  it('importDataSource sends the required Windows platform in the request', async () => {
    requestMock.mockResolvedValueOnce('job-1' as never);
    const result = await importDataSource({
      sourcePath: '/evidence/disk.E01',
      platform: 'windows',
    });
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.IMPORT_DATA_SOURCE, {
      request: {
        sourcePath: '/evidence/disk.E01',
        platform: 'windows',
      },
    });
    expect(result).toBe('job-1');
  });

  it('importDataSource sends the required Linux platform and optional profile', async () => {
    requestMock.mockResolvedValueOnce('job-2' as never);
    const result = await importDataSource({
      sourcePath: '/evidence/linux.raw',
      platform: 'linux',
      profile: 'ubuntu-server',
    });
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.IMPORT_DATA_SOURCE, {
      request: {
        sourcePath: '/evidence/linux.raw',
        platform: 'linux',
        profile: 'ubuntu-server',
      },
    });
    expect(result).toBe('job-2');
  });

  it('importDataSource sends linux cluster source kind when requested', async () => {
    requestMock.mockResolvedValueOnce('job-cluster' as never);
    const result = await importDataSource({
      sourcePath: '/evidence/pve-cluster',
      sourceKind: 'linuxEvidenceSet',
      platform: 'linux',
      profile: 'pve',
    });
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.IMPORT_DATA_SOURCE, {
      request: {
        sourcePath: '/evidence/pve-cluster',
        sourceKind: 'linuxEvidenceSet',
        platform: 'linux',
        profile: 'pve',
      },
    });
    expect(result).toBe('job-cluster');
  });

  it('getFileChildrenPage sends paging parameters', async () => {
    protoMock.mockResolvedValueOnce(create(GetFileChildrenResponseSchema, { result: { case: 'value', value: {} } }));
    await getFileChildrenPage('parent-2', 5, 50, false);
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_CHILDREN_REQUEST, GetFileChildrenRequestSchema,
      { parentId: 'parent-2', offset: 5n, limit: 50, showHidden: false }, GetFileChildrenResponseSchema);
  });

  it('openFileHandle sends the catalog file reference', async () => {
    protoMock.mockResolvedValueOnce(
      create(OpenFileHandleResponseSchema, { result: { case: 'value', value: { handleId: 'h-1', size: 12n } } }),
    );
    const fileRef = fileReferenceMessage('file-1');
    await openFileHandle(fileRef);
    expect(protoMock).toHaveBeenCalledWith(
      COMMANDS.files.OPEN_FILE_HANDLE_REQUEST,
      OpenFileHandleRequestSchema,
      { fileRef, expectedSessionBinding: undefined },
      OpenFileHandleResponseSchema,
    );
  });

  it('closeFileHandle sends the opaque handle ID', async () => {
    protoMock.mockResolvedValueOnce(
      create(CloseFileHandleResponseSchema, { result: { case: 'value', value: { closed: true } } }),
    );
    await closeFileHandle('preview-1');
    expect(protoMock).toHaveBeenCalledWith(
      COMMANDS.files.CLOSE_FILE_HANDLE,
      CloseFileHandleRequestSchema,
      { handleId: 'preview-1' },
      CloseFileHandleResponseSchema,
    );
  });

  it('readFileRange sends the request object', async () => {
    const req = { handleId: 'h-1', offset: 0n, length: 1024 };
    protoMock.mockResolvedValueOnce(
      create(ReadFileRangeResponseSchema, { result: { case: 'value', value: { offset: 0n, data: new Uint8Array() } } }),
    );
    await readFileRange(req);
    expect(protoMock).toHaveBeenCalledWith(
      COMMANDS.files.READ_FILE_RANGE,
      ReadFileRangeRequestSchema,
      req,
      ReadFileRangeResponseSchema,
    );
  });

  it('routes BitLocker inspection and catalog import by source and partition', async () => {
    requestMock.mockResolvedValue({} as never);
    await inspectBitLockerVolume('source-1', 2);
    await importUnlockedBitLockerCatalog('source-1', 2);
    await lockBitLockerVolume('source-1', 2);
    await restorePersistedBitLockerKey('source-1', 2);
    await forgetPersistedBitLockerKey('source-1', 2);
    expect(requestMock).toHaveBeenNthCalledWith(1, COMMANDS.files.INSPECT_BITLOCKER_VOLUME, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
    expect(requestMock).toHaveBeenNthCalledWith(2, COMMANDS.files.IMPORT_UNLOCKED_BITLOCKER_CATALOG, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
    expect(requestMock).toHaveBeenNthCalledWith(3, COMMANDS.files.LOCK_BITLOCKER_VOLUME, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
    expect(requestMock).toHaveBeenNthCalledWith(4, COMMANDS.files.RESTORE_PERSISTED_BITLOCKER_KEY, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
    expect(requestMock).toHaveBeenNthCalledWith(5, COMMANDS.files.FORGET_PERSISTED_BITLOCKER_KEY, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
  });

  it('passes BitLocker credentials only to the selected unlock command', async () => {
    requestMock.mockResolvedValue({} as never);
    await unlockBitLockerWithPassword('source-1', 2, 'test-password');
    await unlockBitLockerWithRecoveryPassword('source-1', 2, 'test-recovery');
    expect(requestMock).toHaveBeenNthCalledWith(1, COMMANDS.files.UNLOCK_BITLOCKER_WITH_PASSWORD, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
      credential: 'test-password',
    });
    expect(requestMock).toHaveBeenNthCalledWith(2, COMMANDS.files.UNLOCK_BITLOCKER_WITH_RECOVERY_PASSWORD, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
      credential: 'test-recovery',
    });
  });

  it('routes dictionary attack lifecycle calls without reading the dictionary', async () => {
    requestMock.mockResolvedValue({
      taskId: 'task-1',
      phase: 'running',
      testedCandidates: 4,
      bytesProcessed: 32,
      totalBytes: 128,
    } as never);
    await startBitLockerDictionaryAttack('source-1', 2, 'D:\\evidence\\passwords.txt');
    await getBitLockerDictionaryAttackStatus('source-1', 2);
    await cancelBitLockerDictionaryAttack('source-1', 2);
    expect(requestMock).toHaveBeenNthCalledWith(1, COMMANDS.files.START_BITLOCKER_DICTIONARY_ATTACK, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
      dictionaryPath: 'D:\\evidence\\passwords.txt',
      backend: 'cpu',
    });
    expect(requestMock).toHaveBeenNthCalledWith(2, COMMANDS.files.GET_BITLOCKER_DICTIONARY_ATTACK_STATUS, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
    expect(requestMock).toHaveBeenNthCalledWith(3, COMMANDS.files.CANCEL_BITLOCKER_DICTIONARY_ATTACK, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
    });
  });

  it('passes the memory image only to the dedicated BitLocker recovery command', async () => {
    requestMock.mockResolvedValue({} as never);
    await unlockBitLockerWithMemoryImage('source-1', 2, 'D:\\evidence\\memory.raw');

    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.UNLOCK_BITLOCKER_WITH_MEMORY_IMAGE, {
      dataSourceId: 'source-1',
      partitionIndex: 2,
      memoryImagePath: 'D:\\evidence\\memory.raw',
    });
  });

  it('cancelImport sends jobId', async () => {
    requestMock.mockResolvedValueOnce(undefined as never);
    await cancelImport('job-1');
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.CANCEL_IMPORT, { jobId: 'job-1' });
  });

  it('getTextPreview sends fileId and maxBytes', async () => {
    requestMock.mockResolvedValueOnce({ text: 'hello' } as never);
    await getTextPreview('file-1', 2048);
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.GET_TEXT_PREVIEW, {
      fileId: 'file-1',
      maxBytes: 2048,
    });
  });

  it('getTextPreview defaults maxBytes to 1MB', async () => {
    requestMock.mockResolvedValueOnce({ text: 'hello' } as never);
    await getTextPreview('file-1');
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.GET_TEXT_PREVIEW, {
      fileId: 'file-1',
      maxBytes: 1024 * 1024,
    });
  });

  it('getImagePreview sends fileId', async () => {
    requestMock.mockResolvedValueOnce({ base64: 'abc' } as never);
    await getImagePreview('file-2');
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.GET_IMAGE_PREVIEW, {
      fileId: 'file-2',
    });
  });

  it('getImageMetadata sends fileId', async () => {
    requestMock.mockResolvedValueOnce({ status: 'absent' } as never);
    await getImageMetadata('file-image');
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.GET_IMAGE_METADATA, {
      fileId: 'file-image',
    });
  });

  it('analyzeImageSteg sends fileId', async () => {
    requestMock.mockResolvedValueOnce({ status: 'completed' } as never);
    await analyzeImageSteg('file-steg');
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.ANALYZE_IMAGE_STEG, {
      fileId: 'file-steg',
    });
  });

  it('getMediaUrl sends fileId', async () => {
    requestMock.mockResolvedValueOnce({ handleId: 'media-1', size: 12 } as never);
    expect((await getMediaUrl('file-3')).size).toBe(12n);
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.GET_MEDIA_URL, {
      fileId: 'file-3',
    });
  });

  it('getFileJumpContext sends the file reference and options', async () => {
    protoMock.mockResolvedValueOnce(jumpResponse('file-4'));
    const fileRef = fileReferenceMessage('file-4');
    await getFileJumpContext(fileRef, {
      showHidden: true,
      pageLimit: 100,
      sortKey: 'size',
      sortDirection: 'desc',
    });
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_JUMP_CONTEXT, GetFileJumpContextRequestSchema, {
        fileRef,
        showHidden: true,
        pageLimit: 100,
        sortKey: FileSortKey.SIZE,
        sortDirection: FileSortDirection.DESC,
    }, GetFileJumpContextResponseSchema);
  });

  it('getFileJumpContext defaults options', async () => {
    protoMock.mockResolvedValueOnce(jumpResponse('file-5'));
    const fileRef = fileReferenceMessage('file-5');
    await getFileJumpContext(fileRef);
    expect(protoMock).toHaveBeenCalledWith(COMMANDS.files.GET_FILE_JUMP_CONTEXT, GetFileJumpContextRequestSchema, {
        fileRef,
        showHidden: false,
        pageLimit: 500,
        sortKey: FileSortKey.NAME,
        sortDirection: FileSortDirection.ASC,
    }, GetFileJumpContextResponseSchema);
  });

  it('lists persisted deleted recoveries for one source partition', async () => {
    requestMock.mockResolvedValueOnce({ recoveries: [], total: 0 } as never);

    await listDeletedRecoveries('source-1', 2, 100, 50);

    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.LIST_DELETED_RECOVERIES, {
      request: { dataSourceId: 'source-1', partitionIndex: 2, offset: 100, limit: 50 },
    });
  });

  it('runs deleted recovery for the selected partition', async () => {
    requestMock.mockResolvedValueOnce({ dataSourceId: 'source-1', scans: [], failures: [] } as never);

    await runDeletedRecovery('source-1', 2);

    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.RUN_DELETED_RECOVERY, {
      request: { dataSourceId: 'source-1', partitionIndex: 2 },
    });
  });

  it('reads a verified deleted recovery range', async () => {
    requestMock.mockResolvedValueOnce({ bytesBase64: 'AA==' } as never);

    await readDeletedRecoveryRange('source-1', `recovery:${'a'.repeat(64)}`, 4096, 1024);

    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.READ_DELETED_RECOVERY_RANGE, {
      request: {
        dataSourceId: 'source-1',
        recoveryId: `recovery:${'a'.repeat(64)}`,
        offset: 4096,
        length: 1024,
      },
    });
  });

  it('exports a complete deleted recovery without overwrite by default', async () => {
    requestMock.mockResolvedValueOnce({ bytesWritten: 12, sha256: 'abc' } as never);

    await exportDeletedRecovery('source-1', `recovery:${'b'.repeat(64)}`, 'D:/exports/file.bin');

    expect(requestMock).toHaveBeenCalledWith(COMMANDS.files.EXPORT_DELETED_RECOVERY, {
      request: {
        dataSourceId: 'source-1',
        recoveryId: `recovery:${'b'.repeat(64)}`,
        destinationPath: 'D:/exports/file.bin',
        overwrite: false,
      },
    });
  });
});
