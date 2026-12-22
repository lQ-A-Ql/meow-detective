import tree from '../tree.json';
import { hives, keys, values } from '../registry-browser/fixtures';
import {
  ExtractFileResponseSchema,
  GetFileChildrenRequestSchema,
  GetFileChildrenResponseSchema,
  GetFileJumpContextResponseSchema,
  GetFileMetadataResponseSchema,
  GetFileRowsRequestSchema,
  GetFileRowsResponseSchema,
  GetFileTreeResponseSchema,
} from '@/gen/proto/meow/evidence/v1/catalog_pb';
import {
  CloseFileHandleResponseSchema,
  OpenFileHandleRequestSchema,
  OpenFileHandleResponseSchema,
  ReadFileRangeRequestSchema,
  ReadFileRangeResponseSchema,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';
import {
  DocumentPreviewResponseSchema,
  ImagePreviewResponseSchema,
  MediaUrlResponseSchema,
  TextPreviewResponseSchema,
} from '@/gen/proto/meow/preview/content/v1/content_pb';
import { ImageMetadataResponseSchema, MetadataStatus } from '@/gen/proto/meow/preview/image/v1/image_pb';
import { ImageStegResponseSchema, Status as StegStatus } from '@/gen/proto/meow/preview/steg/v1/steg_pb';
import { TechnicalFileResponseSchema } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';
import { ListMountsResponseSchema } from '@/gen/proto/meow/mount/v1/mount_pb';
import { ListDigestResultsResponseSchema } from '@/gen/proto/meow/digest/v1/list_pb';
import { ReadLineageResponseSchema } from '@/gen/proto/meow/lineage/v1/lineage_pb';
import { ListDeletedRecoveriesResponseSchema } from '@/gen/proto/meow/recovery/deleted/v1/deleted_pb';
import {
  CloseHiveResponseSchema,
  HiveReadState,
  ItemReadState,
  ListHivesResponseSchema,
  ListSubkeysRequestSchema,
  ListSubkeysResponseSchema,
  ListValuesRequestSchema,
  ListValuesResponseSchema,
  OpenHiveResponseSchema,
  OverlaySource,
  ReadValueRangeResponseSchema,
  ResolveKeyRequestSchema,
  ResolveKeyResponseSchema,
  SearchHiveResponseSchema,
  ValueDecodeStatus,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { asBigInt, decode, fileRef, mockBinding, ok, sourceRevision, type MockHandler } from '../proto-util';

type RawTreeNode = {
  id: string;
  name: string;
  depth: number;
  hasChildren: boolean;
  dataSourceId?: string;
  entryType?: string;
  deleted?: boolean;
  hidden?: boolean;
  system?: boolean;
  expanded?: boolean;
  size?: number;
};

type RawFileRow = {
  id: string;
  parentId?: string;
  path: string;
  name: string;
  entryType: string;
  size?: number;
  ext?: string;
  deleted?: boolean;
  hidden?: boolean;
  system?: boolean;
  readOnly?: boolean;
  archive?: boolean;
  encrypted?: boolean;
  modifiedAt?: string;
  createdAt?: string;
  accessedAt?: string;
  hashSha256?: string;
  dataSourceId?: string;
};

const rootNodes: RawTreeNode[] = [
  {
    id: 'mock-root-win',
    name: '[P1] Windows',
    depth: 0,
    hasChildren: true,
    dataSourceId: 'source-mock-e01',
    entryType: 'directory',
    system: true,
    expanded: true,
  },
  {
    id: 'mock-root-linux',
    name: 'PVE evidence set',
    depth: 0,
    hasChildren: true,
    dataSourceId: 'source-mock-linux',
    entryType: 'directory',
  },
  {
    id: 'mock-root-android',
    name: 'Pixel 8 sparse image',
    depth: 0,
    hasChildren: true,
    dataSourceId: 'source-mock-android',
    entryType: 'directory',
  },
];

function inferSourceId(fileId: string): string {
  const found = (tree.files as RawFileRow[]).find((file) => file.id === fileId);
  if (found?.dataSourceId) return found.dataSourceId;
  if (fileId.includes('linux')) return 'source-mock-linux';
  if (fileId.includes('android')) return 'source-mock-android';
  return 'source-mock-e01';
}

function toTreeNode(node: RawTreeNode) {
  const sourceId = node.dataSourceId ?? inferSourceId(node.id);
  return {
    id: node.id,
    name: node.name,
    depth: node.depth,
    hasChildren: Boolean(node.hasChildren),
    dataSourceId: sourceId,
    entryType: node.entryType ?? 'directory',
    size: node.size !== undefined ? asBigInt(node.size) : undefined,
    deleted: Boolean(node.deleted),
    hidden: Boolean(node.hidden),
    system: Boolean(node.system),
    encrypted: false,
    expanded: Boolean(node.expanded),
    evidenceRef: fileRef(sourceId, node.id),
  };
}

function toFileRow(row: RawFileRow) {
  const sourceId = row.dataSourceId ?? inferSourceId(row.id);
  return {
    id: row.id,
    parentId: row.parentId,
    path: row.path,
    name: row.name,
    entryType: row.entryType,
    size: row.size !== undefined ? asBigInt(row.size) : undefined,
    ext: row.ext ?? (row.name.includes('.') ? row.name.slice(row.name.lastIndexOf('.') + 1) : undefined),
    deleted: Boolean(row.deleted),
    hidden: Boolean(row.hidden),
    system: Boolean(row.system),
    readOnly: Boolean(row.readOnly),
    archive: Boolean(row.archive),
    encrypted: Boolean(row.encrypted),
    createdAt: row.createdAt ?? '2026-10-08T09:12:00Z',
    modifiedAt: row.modifiedAt ?? '2026-10-10T10:25:00Z',
    accessedAt: row.accessedAt ?? '2026-10-10T11:10:00Z',
    hashSha256: row.hashSha256,
    evidenceRef: fileRef(sourceId, row.id),
  };
}

const sampleText = [
  '2026-10-10T09:42:11Z [INFO]  wininit: Started service Windows Event Log',
  '2026-10-10T09:43:02Z [WARN]  Security: 4625 Failed logon attempt from 10.20.8.14 (user=admin)',
  '2026-10-10T09:43:18Z [INFO]  Security: 4624 Successful logon type 3 from 10.20.8.14',
  '2026-10-10T09:44:05Z [WARN]  PowerShell: EncodedCommand observed in parent cmd.exe (PID 4128)',
  '2026-10-10T09:46:33Z [INFO]  System: Service scheduled task \\Microsoft\\UpdateCheck registered',
].join('\n');

export const filesAndPreviewHandlers: Record<string, MockHandler> = {
  get_file_tree_request: () => ok(GetFileTreeResponseSchema, { nodes: rootNodes.map(toTreeNode) }),

  get_file_children_request: (payload) => {
    const req = decode(GetFileChildrenRequestSchema, payload);
    const key = req.directoryRef?.target.case === 'file' ? req.directoryRef.target.value.fileEntryId : '';
    const raw = ((tree.children as Record<string, RawTreeNode[]>)[key] ?? []) as RawTreeNode[];
    return ok(GetFileChildrenResponseSchema, {
      children: raw.map(toTreeNode),
      totalCount: asBigInt(raw.length),
      offset: 0n,
      limit: req.limit ?? 500,
      truncated: false,
    });
  },

  get_file_rows_request: (payload) => {
    const req = decode(GetFileRowsRequestSchema, payload);
    const parentId =
      req.directoryRef?.target.case === 'file' ? req.directoryRef.target.value.fileEntryId : 'mock-root-win';
    const candidate = (tree.rows as Record<string, RawFileRow[]>)[parentId];
    const fallback = (tree.rows as Record<string, RawFileRow[]>)['mock:[P1] Windows/Windows/System32'] ?? [];
    const all = Array.isArray(candidate) && candidate.length > 0 ? candidate : fallback;
    const filtered = req.showHidden === false ? all.filter((row) => !row.hidden && !row.system) : all;
    return ok(GetFileRowsResponseSchema, {
      rows: filtered.map(toFileRow),
      totalCount: asBigInt(filtered.length),
      offset: 0n,
      limit: req.limit ?? 500,
      truncated: false,
    });
  },

  get_file_metadata: () => {
    const first = (tree.files as RawFileRow[])[0];
    return ok(GetFileMetadataResponseSchema, toFileRow(first));
  },
  get_file_jump_context: () => {
    const first = (tree.files as RawFileRow[])[0];
    return ok(GetFileJumpContextResponseSchema, {
      target: toFileRow(first),
      ancestorDirectoryIds: ['mock-root-win'],
      ancestorNodes: [toTreeNode(rootNodes[0])],
      ancestorsComplete: true,
      rowOffset: 0n,
      requiresShowHidden: false,
    });
  },

  open_file_handle_request: (payload) => {
    const req = decode(OpenFileHandleRequestSchema, payload);
    const sourceId =
      req.fileRef?.target.case === 'file'
        ? (req.fileRef.target.value.generation?.sourceRevision?.sourceId ?? 'source-mock-e01')
        : 'source-mock-e01';
    const entryId = req.fileRef?.target.case === 'file' ? req.fileRef.target.value.fileEntryId : 'unknown';
    const file = (tree.files as RawFileRow[]).find((entry) => entry.id === entryId);
    const size = asBigInt(file?.size ?? 4096);
    return ok(OpenFileHandleResponseSchema, {
      handleId: `handle-${sourceId}::${entryId}`,
      size,
      mime: 'text/plain',
      binding: mockBinding(sourceId),
    });
  },
  close_file_handle: () => ok(CloseFileHandleResponseSchema, { closed: true }),
  read_file_range: (payload) => {
    const req = decode(ReadFileRangeRequestSchema, payload);
    const sourceId = req.handleId.startsWith('handle-')
      ? req.handleId.slice(7).split('::')[0] || 'source-mock-e01'
      : 'source-mock-e01';
    const offset = Number(req.offset ?? 0n);
    const length = Math.min(Number(req.length ?? 512), 4096);
    const data = new Uint8Array(length);
    for (let i = 0; i < length; i += 1) data[i] = (offset + i) % 256;
    return ok(ReadFileRangeResponseSchema, {
      offset: asBigInt(offset),
      eof: offset + length >= 4096,
      data,
      sourceRevision: sourceRevision(sourceId),
    });
  },
  get_text_preview: () =>
    ok(TextPreviewResponseSchema, {
      content: sampleText,
      encoding: 'utf-8',
      isTruncated: false,
      lineCount: sampleText.split('\n').length,
      isBinary: false,
      language: 'log',
      binding: mockBinding('source-mock-e01'),
    }),
  get_image_preview: () =>
    ok(ImagePreviewResponseSchema, {
      mimeType: 'image/png',
      data: new Uint8Array(),
      width: 0,
      height: 0,
      size: 0n,
      binding: mockBinding('source-mock-e01'),
    }),
  get_document_preview: () =>
    ok(DocumentPreviewResponseSchema, {
      kind: 'text',
      summary: sampleText,
      sections: [],
      truncated: false,
      warnings: [],
      binding: mockBinding('source-mock-e01'),
    }),
  get_media_url: () =>
    ok(MediaUrlResponseSchema, {
      handleId: 'mock-media',
      mimeType: 'text/plain',
      size: 0n,
      binding: mockBinding('source-mock-e01'),
    }),
  get_image_metadata: () =>
    ok(ImageMetadataResponseSchema, {
      status: MetadataStatus.ABSENT,
      warnings: [],
      exifBlocks: [],
      binding: mockBinding('source-mock-e01'),
    }),
  analyze_image_steg: () =>
    ok(ImageStegResponseSchema, {
      status: StegStatus.UNSUPPORTED,
      planes: [],
      blocks: [],
      blocksScored: 0,
      blocksTotal: 0,
      warnings: [],
      binding: mockBinding('source-mock-e01'),
    }),
  inspect_ntfs_file: () =>
    ok(TechnicalFileResponseSchema, {
      inode: 0n,
      sequenceNumber: 0,
      flags: 0,
      recordOffset: 0n,
      recordSize: 0,
      recordRaw: new Uint8Array(),
      recordDecoded: new Uint8Array(),
      sourceRanges: [],
      attributes: [],
      binding: mockBinding('source-mock-e01'),
    }),
  extract_file: () =>
    ok(ExtractFileResponseSchema, {
      bytesWritten: 0n,
      sha256: 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855',
      destinationFileName: 'sample.bin',
      sizeVerified: true,
      auditPersisted: true,
    }),

  list_mounts: () => ok(ListMountsResponseSchema, { items: [] }),
  list_evidence_digests: () => ok(ListDigestResultsResponseSchema, { results: [] }),
  get_evidence_lineage: () =>
    ok(ReadLineageResponseSchema, {
      manifestSha256: '',
      highWater: 0n,
      entries: [],
      nodesVisited: 0n,
      edgesVisited: 0n,
      stopReasons: [],
    }),
  list_deleted_recoveries: () =>
    ok(ListDeletedRecoveriesResponseSchema, { recoveries: [], offset: 0n, limit: 50, total: 0n }),

  // Registry Browser (reuses synthetic fixtures from mocks/registry-browser/fixtures.ts)
  list_registry_hives: () =>
    ok(ListHivesResponseSchema, {
      hives: hives.map((item) => ({
        dataSourceId: item.dataSourceId,
        name: item.name,
        profileLabel: item.profileLabel,
        evidencePath: item.evidencePath,
        byteLength: item.byteLength,
        readState: item.readState === 'locked' ? HiveReadState.LOCKED : HiveReadState.READABLE,
        partitionIndex: item.partitionIndex,
        fileRef: item.fileRef,
      })),
    }),
  open_registry_hive: () => {
    const first = hives[0];
    return ok(OpenHiveResponseSchema, {
      sessionId: 'reg-session-1',
      hive: {
        dataSourceId: first.dataSourceId,
        name: first.name,
        profileLabel: first.profileLabel,
        evidencePath: first.evidencePath,
        byteLength: first.byteLength,
        readState: HiveReadState.READABLE,
        partitionIndex: first.partitionIndex,
        fileRef: first.fileRef,
      },
      diagnostics: [],
    });
  },
  resolve_registry_key: (payload) => {
    const req = decode(ResolveKeyRequestSchema, payload);
    const match = keys.find((item) => item.path === req.keyPath) ?? keys[0];
    return ok(ResolveKeyResponseSchema, {
      keyId: match.keyId,
      name: match.name,
      path: match.path,
      cellOffset: match.cellOffset,
      subkeyCount: match.subkeyCount,
      valueCount: match.valueCount,
      readState: ItemReadState.READABLE,
      overlaySource: OverlaySource.BASE,
    });
  },
  list_registry_subkeys: (payload) => {
    const req = decode(ListSubkeysRequestSchema, payload);
    const parent = keys.find((item) => item.keyId === req.keyId);
    const items = parent ? keys.filter((item) => (parent.children ?? []).includes(item.keyId)) : keys.slice(0, 2);
    return ok(ListSubkeysResponseSchema, {
      keys: items.map((item) => ({
        keyId: item.keyId,
        name: item.name,
        path: item.path,
        cellOffset: item.cellOffset,
        subkeyCount: item.subkeyCount,
        valueCount: item.valueCount,
        readState: ItemReadState.READABLE,
        overlaySource: OverlaySource.BASE,
      })),
      diagnostics: [],
    });
  },
  list_registry_values: (payload) => {
    const req = decode(ListValuesRequestSchema, payload);
    const items = values.filter((item) => !req.keyId || item.keyId === req.keyId);
    return ok(ListValuesResponseSchema, {
      values: items.map((item) => ({
        valueId: item.valueId,
        name: item.name,
        typeName: item.typeName,
        typeCode: item.typeCode,
        byteLength: item.byteLength,
        preview: item.preview,
        cellOffset: item.cellOffset,
        readState: ItemReadState.READABLE,
        overlaySource: OverlaySource.BASE,
        dataOverlaySource: OverlaySource.BASE,
      })),
      diagnostics: [],
    });
  },
  read_registry_value_range: () => {
    const decodedText = 'C:\\Program Files\\Meow\\agent.exe';
    const bytes = new TextEncoder().encode(decodedText);
    return ok(ReadValueRangeResponseSchema, {
      valueId: values[0]?.valueId ?? 'val-1',
      offset: 0n,
      totalLength: BigInt(bytes.length),
      bytes,
      eof: true,
      decodeStatus: ValueDecodeStatus.DECODED,
      overlaySource: OverlaySource.BASE,
      diagnostics: [],
      decodedText,
    });
  },
  close_registry_hive: () => ok(CloseHiveResponseSchema, true),
  search_registry_hive: () =>
    ok(SearchHiveResponseSchema, {
      hits: [],
      scannedKeys: 0,
      scannedValues: 0,
      skippedCount: 0,
      truncated: false,
      totalMatches: 0n,
      complete: true,
    }),
};
