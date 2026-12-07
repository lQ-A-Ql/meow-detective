import type { StructureRunSubmissionResult } from './structureRun';
import type {
  DataSourceSummary as ProtoSource,
  DataSourcePartition as ProtoPartition,
  DataSourceDerivation as ProtoDerivation,
  DataSourceDerivationParent as ProtoParent,
  DataSourceDerivationLocator as ProtoLocator,
  LinuxRootMount as ProtoRoot,
} from '@/gen/proto/meow/sources/v1/sources_pb';

export type DataSourceSummary = Omit<
  ProtoSource,
  '$typeName' | 'platform' | 'structureRun' | 'partitions' | 'linuxRootMounts' | 'derivation'
> & {
  platform: 'windows' | 'linux' | 'android';
  structureRun?: StructureRunSubmissionResult;
  partitions: DataSourcePartition[];
  linuxRootMounts: LinuxRootMount[];
  derivation?: DataSourceDerivation;
};
export type DataSourceDerivationParent = Omit<ProtoParent, '$typeName'>;
export type DataSourceDerivationLocator = Omit<ProtoLocator, '$typeName'>;
export type DataSourceDerivation = Omit<ProtoDerivation, '$typeName' | 'parents' | 'locator'> & {
  parents: DataSourceDerivationParent[];
  locator?: DataSourceDerivationLocator;
};
export type LinuxRootMount = Omit<ProtoRoot, '$typeName'>;
export type DataSourcePartition = Omit<ProtoPartition, '$typeName'>;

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

export interface BitLockerProtector {
  code: number;
  kind: 'clearKey' | 'recoveryPassword' | 'password' | 'tpm' | 'startupKey' | 'unknown';
  label: string;
  unlockable: boolean;
}

export type BitLockerVolumeStatus = Omit<
  import('@/gen/proto/meow/bitlocker/v1/bitlocker_pb').VolumeStatus,
  '$typeName' | 'protectors' | 'recoveryPasswordReconstruction'
> & {
  protectors: BitLockerProtector[];
  recoveryPasswordReconstruction?: RecoveryPasswordReconstruction;
};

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

export type BitLockerCatalogImport = Omit<
  import('@/gen/proto/meow/bitlocker/v1/bitlocker_pb').CatalogImport,
  '$typeName' | 'volume'
> & {
  volume: BitLockerVolumeStatus;
};
