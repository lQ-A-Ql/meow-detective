import type { MessageInitShape } from '@bufbuild/protobuf';
import type { ExtractFileRequestSchema } from '@/gen/proto/meow/evidence/v1/catalog_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { FileExtractionProgress as ProtoFileProgress } from '@/gen/proto/meow/events/analysis/v1/analysis_pb';
import type { TechnicalFile } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';

export type {
  FileTreeNode,
  FileChildrenPage,
  FileEntryRow,
  FileRowsPage,
  FileJumpContext,
  FileExtractionResult,
} from '@/features/files/model/catalog';

export type FileExtractionPhase =
  'preparing' | 'copying' | 'finalizing' | 'completed' | 'completedWithWarning' | 'failed';

export type FileExtractionProgress = Omit<ProtoFileProgress, '$typeName' | 'phase'> & {
  phase: FileExtractionPhase;
};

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

export type ExtractFileRequest = Omit<MessageInitShape<typeof ExtractFileRequestSchema>, 'fileRef'> & {
  fileRef: EvidenceRef;
};

export type NtfsTechnicalFile = TechnicalFile;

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
