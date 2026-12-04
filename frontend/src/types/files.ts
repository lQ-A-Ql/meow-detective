export interface FileTreeNode {
  id: string;
  name: string;
  depth: number;
  hasChildren: boolean;
  dataSourceId?: string;
  entryType?: 'file' | 'directory';
  size?: number;
  deleted: boolean;
  hidden: boolean;
  system: boolean;
  encrypted?: boolean;
  nodeType?: string;
  status?: string;
  expanded?: boolean;
  active?: boolean;
}

export interface FileChildrenPage {
  children: FileTreeNode[];
  totalCount: number;
  offset?: number;
  limit?: number;
  truncated?: boolean;
}

export interface FileEntryRow {
  id: string;
  parentId?: string;
  path: string;
  name: string;
  entryType: 'file' | 'directory';
  size?: number;
  ext?: string;
  deleted: boolean;
  hidden: boolean;
  system: boolean;
  readOnly: boolean;
  archive: boolean;
  unixMode?: number;
  encrypted?: boolean;
  createdAt?: string;
  modifiedAt?: string;
  accessedAt?: string;
  changedAt?: string;
  hashSha256?: string;
}

export type FileExtractionPhase =
  'preparing' | 'copying' | 'finalizing' | 'completed' | 'completedWithWarning' | 'failed';

export interface FileExtractionProgress {
  operationId: string;
  fileId: string;
  phase: FileExtractionPhase;
  bytesWritten: number;
  totalBytes?: number;
  percent?: number;
}

export interface FileExtractionResult {
  fileId: string;
  bytesWritten: number;
  sourceSize?: number;
  sha256: string;
  destinationFileName: string;
  sizeVerified: boolean;
  auditPersisted: boolean;
  warning?: string;
}

export type BitLockerDictionaryBackend = 'cpu' | 'gpu';
export type BitLockerDictionaryAttackPhase =
  'queued' | 'running' | 'cancelling' | 'found' | 'exhausted' | 'cancelled' | 'failed';

/**
 * Progress for a BitLocker password-dictionary attempt.
 *
 * Candidate values and backend error details deliberately never cross the
 * IPC boundary. The UI only receives bounded progress counters and a coarse
 * terminal phase.
 */
export interface BitLockerDictionaryAttack {
  taskId: string;
  phase: BitLockerDictionaryAttackPhase;
  backend: BitLockerDictionaryBackend;
  testedCandidates: number;
  bytesProcessed: number;
  totalBytes: number;
  error?: string;
}

export type HexSearchMode = 'hex' | 'ascii';
export type HexSearchPhase = 'queued' | 'running' | 'cancelling' | 'completed' | 'cancelled' | 'failed';

export interface HexSearchRequest {
  fileId: string;
  mode: HexSearchMode;
  pattern: string;
  maxMatches?: number;
}

export interface HexSearchFileRequest {
  fileId: string;
}

export interface HexSearchStatus {
  taskId: string;
  fileId: string;
  phase: HexSearchPhase;
  scannedBytes: number;
  totalBytes: number;
  matches: number[];
  truncated: boolean;
  error?: string;
}

export interface ExtractFileRequest {
  operationId: string;
  fileId: string;
  destinationPath: string;
  overwrite: boolean;
}

export interface FileRowsPage {
  rows: FileEntryRow[];
  totalCount: number;
  offset: number;
  limit: number;
  truncated: boolean;
}

export interface FileJumpContext {
  target: FileEntryRow;
  directory: FileEntryRow;
  ancestorDirectoryIds: string[];
  ancestorNodes: FileTreeNode[];
  ancestorsComplete: boolean;
  rowOffset: number;
  requiresShowHidden: boolean;
}

export interface ForensicDataRun {
  header: number;
  lengthFieldSize: number;
  offsetFieldSize: number;
  clusterCount: number;
  /** Supplied as `null` when the run has no relative LCN (Rust Option without skip_serializing_if). */
  relativeLcn?: number | null;
  absoluteLcn?: number | null;
  logicalOffset: number;
  raw: number[];
  physicalOffset?: number | null;
}

export interface NtfsTechnicalAttribute {
  recordOffset: number;
  attributeType: number;
  name?: string;
  instance: number;
  nonResident: boolean;
  allocatedSize?: number;
  realSize?: number;
  initializedSize?: number;
  raw: number[];
  dataRuns: ForensicDataRun[];
}

export interface NtfsTechnicalFile {
  inode: number;
  sequenceNumber: number;
  flags: number;
  parentReference?: number;
  recordOffset: number;
  recordSize: number;
  recordRaw: number[];
  recordDecoded: number[];
  sourceRanges: NtfsRecordSourceRange[];
  attributes: NtfsTechnicalAttribute[];
}

export interface NtfsRecordSourceRange {
  recordOffset: number;
  sourceOffset: number;
  length: number;
}

export type ImportTargetPlatform = 'windows' | 'linux' | 'android';
export type ImportSourceKind = 'auto' | 'linuxEvidenceSet' | 'localDisk';

export interface ImportDataSourceRequest {
  clientRequestKey?: string;
  sourcePath: string;
  sourceKind?: ImportSourceKind;
  platform: ImportTargetPlatform;
  profile?: string;
}

export interface LocalDisk {
  diskNumber: number;
  path: string;
  size: number;
}
