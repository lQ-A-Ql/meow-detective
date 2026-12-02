import type { StructureRunSubmissionResult } from './structureRun';

export interface DataSourceSummary {
  id: string;
  name: string;
  kind: 'e01' | 'raw' | 'local_disk' | 'logical_directory' | 'logical_archive' | 'android_sparse' | string;
  sourcePath: string;
  importedAt: string;
  fileCount?: number;
  storageModel?: string;
  sourceDbRelPath?: string;
  indexRelPath?: string;
  stagingRelPath?: string;
  platform: 'windows' | 'linux' | 'android';
  profile?: string;
  importState?: 'pending' | 'importing' | 'ready' | 'ready_metadata' | 'failed' | string;
  schemaVersion?: string;
  lastError?: string;
  structureRun?: StructureRunSubmissionResult;
  catalogVersion?: string;
  sourceHash?: string;
  hashStatus?: string;
  originalDiskSha256?: string;
  originalDiskHashStatus?: string;
  canonicalPath?: string;
  evidenceSize?: number;
  readerKind?: string;
  provenanceStatus?: string;
  warnings?: string[];
  gptDiskGuid?: string;
  partitions?: DataSourcePartition[];
  linuxRootMounts?: LinuxRootMount[];
  derivation?: DataSourceDerivation;
}

export interface DataSourceDerivationParent {
  dataSourceId: string;
  name: string;
  kind: string;
  revision: number;
}

export interface DataSourceDerivationLocator {
  parentDataSourceId: string;
  parentFileId?: string;
  nestedFilePath: string;
  offset: number;
  length: number;
  probeKind: string;
}

export interface DataSourceDerivation {
  relationKind: string;
  parents: DataSourceDerivationParent[];
  locator?: DataSourceDerivationLocator;
}

export interface LinuxRootMount {
  fstabPartitionIndex: number;
  sourceSpec: string;
  evidencePath: string;
  evidenceLine: number;
  status: 'confirmed' | 'ambiguous' | 'unresolved' | string;
  resolvedPartitionIndex?: number;
  filesystemUuid?: string;
  gptPartitionUuid?: string;
}

export interface NestedEvidenceLineage {
  parentFileId?: string;
  parentDataSourceId: string;
  nestedFilePath: string;
  derivedDataSourceId?: string;
  offset: number;
  length: number;
  probeKind: string;
}

export interface NestedEvidenceMaterialized {
  lineage: NestedEvidenceLineage;
  derivedDataSourceId: string;
  importState: string;
  importJobId?: string;
}

export interface DataSourcePartition {
  index: number;
  name: string;
  kindLabel: string;
  status: string;
  offset: number;
  length: number;
  typeGuid?: string;
  /** GPT unique partition GUID (Linux PARTUUID), distinct from filesystem UUID. */
  gptPartitionUuid?: string;
  filesystemUuid?: string;
  filesystem?: string;
  unlockHint?: string;
}

export interface BitLockerProtector {
  code: number;
  kind: 'clearKey' | 'recoveryPassword' | 'password' | 'tpm' | 'startupKey' | 'unknown';
  label: string;
  unlockable: boolean;
}

export interface BitLockerVolumeStatus {
  dataSourceId: string;
  partitionIndex: number;
  unlocked: boolean;
  encryptionMethod: string;
  encryptionMethodCode: number;
  decryptable: boolean;
  bytesPerSector: number;
  metadataFingerprint: string;
  metadataCopyCount: number;
  protectors: BitLockerProtector[];
  supportsPassword: boolean;
  supportsRecoveryPassword: boolean;
  storedKeyAvailable: boolean;
  plaintextFilesystem?: string;
  recoveryPasswordReconstruction?: RecoveryPasswordReconstruction;
}

/**
 * Transient reveal carried only by memory-image unlock responses. The
 * password (when present) is a live secret shown to the investigator; it is
 * never persisted or reported.
 */
export interface RecoveryPasswordReconstruction {
  status: 'recovered' | 'unavailable';
  password?: string;
  volumeGuid?: string;
  protectorGuid?: string;
  reverseDatumFingerprint?: string;
  reason?: string;
}

export interface BitLockerCatalogImport {
  volume: BitLockerVolumeStatus;
  imported: boolean;
  fileCount?: number;
  directoryCount?: number;
  totalSize?: number;
  warnings?: string[];
}
