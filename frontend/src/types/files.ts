import type { MessageInitShape } from '@bufbuild/protobuf';
import type { ExtractFileRequestSchema } from '@/gen/proto/meow/evidence/v1/catalog_pb';
import type { FileExtractionProgress as ProtoFileProgress } from '@/gen/proto/meow/events/analysis/v1/analysis_pb';
import type {
  AlternateStream as NtfsAlternateStream,
  SourceRange as NtfsSourceRange,
  TechnicalFile,
} from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';
import type { ImportDataSourceRequestSchema } from '@/gen/proto/meow/imports/v1/imports_pb';
import type { StartSearchRequestSchema, SearchFileRequestSchema } from '@/gen/proto/meow/preview/hex/v1/hex_pb';
import type { EvidenceRef } from './evidenceReference';

export type {
  FileTreeNode,
  FileChildrenPage,
  FileEntryRow,
  FileRowsPage,
  FileJumpContext,
  FileExtractionResult,
} from './catalog';
export type { NtfsAlternateStream, NtfsSourceRange };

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
export type BitLockerDictionaryAttack = Omit<
  import('@/gen/proto/meow/bitlocker/v1/bitlocker_pb').DictionaryAttack,
  '$typeName' | 'phase' | 'backend'
> & {
  phase: BitLockerDictionaryAttackPhase;
  backend: BitLockerDictionaryBackend;
};

export type HexSearchMode = 'hex' | 'ascii';
export type HexSearchPhase = 'queued' | 'running' | 'cancelling' | 'completed' | 'cancelled' | 'failed';

export type HexSearchRequest = Omit<MessageInitShape<typeof StartSearchRequestSchema>, 'fileRef' | 'mode'> & {
  fileRef: EvidenceRef;
  mode: HexSearchMode;
};

export type HexSearchFileRequest = Omit<MessageInitShape<typeof SearchFileRequestSchema>, 'fileRef'> & {
  fileRef: EvidenceRef;
};

export type HexSearchStatus = Omit<
  import('@/gen/proto/meow/preview/hex/v1/hex_pb').SearchStatus,
  '$typeName' | 'phase'
> & {
  phase: HexSearchPhase;
};

export type ExtractFileRequest = Omit<MessageInitShape<typeof ExtractFileRequestSchema>, 'fileRef'> & {
  fileRef: EvidenceRef;
};

export type NtfsTechnicalFile = TechnicalFile;

export type ImportTargetPlatform = 'windows' | 'linux' | 'android';
export type ImportSourceKind = 'auto' | 'linuxEvidenceSet' | 'localDisk';

export type ImportDataSourceRequest = Omit<
  MessageInitShape<typeof ImportDataSourceRequestSchema>,
  'sourceKind' | 'platform' | 'caseId' | 'sourcePath'
> & {
  caseId: string;
  sourcePath: string;
  sourceKind?: ImportSourceKind;
  platform: ImportTargetPlatform;
};

export type LocalDisk = Omit<import('@/gen/proto/meow/imports/v1/imports_pb').LocalDisk, '$typeName'>;
