import type { StructureRunJson, StructureRunU64 } from './structureRun';

export interface StructureByteRange {
  start: StructureRunU64;
  length: StructureRunU64;
}

export interface StructureCoverageVersion {
  adapterId: string;
  nativeKind: string;
  nativeValue: string;
  witnessSha256: string;
}

export interface StructureCoverageContext {
  viewId: string;
  nativeNamespace: string;
  version: StructureCoverageVersion;
}

export type StructureKeyBoundary =
  | { kind: 'unbounded_start' }
  | { kind: 'unbounded_end' }
  | { kind: 'before' | 'after'; nativeKeyHex: string; sortKeyHex: string };

export interface StructureKeyRange {
  lower: StructureKeyBoundary;
  upper: StructureKeyBoundary;
}

export interface StructureSequenceRange {
  first: StructureRunU64;
  lastInclusive: StructureRunU64;
}

export type StructureCoverageClock =
  | { kind: 'utc' | 'timezone_unknown'; uncertaintyNanoseconds?: StructureRunU64 }
  | { kind: 'fixed_offset'; seconds: string; uncertaintyNanoseconds?: StructureRunU64 }
  | { kind: 'monotonic'; clockId: string; uncertaintyNanoseconds?: StructureRunU64 };

export type StructureRuntimeComponent =
  | { kind: 'process'; processId: string }
  | { kind: 'memory_region'; processId: string; range: StructureByteRange }
  | { kind: 'native_state'; nativeKind: string; nativeId: string };

export type StructureRuntimeScope =
  | { kind: 'snapshot' }
  | { kind: 'process'; processId: StructureRunU64 }
  | { kind: 'region'; processId?: StructureRunU64; regionId: string; range?: StructureByteRange };

export type StructureTargetKeyRange =
  | { kind: 'all' }
  | { kind: 'exact'; keyHex: string }
  | {
      kind: 'interval';
      lowerKeyHex?: string;
      lowerInclusive?: boolean;
      upperKeyHex?: string;
      upperInclusive?: boolean;
      ordering: string;
      comparatorId?: string;
    };

export type StructureCoverageSelector =
  | { kind: 'block'; viewId: string; range: StructureByteRange }
  | {
      kind: 'file';
      viewId: string;
      namespaceSnapshot: string;
      fileEntryId: string;
      stream?: string;
      range?: StructureByteRange;
    }
  | {
      kind: 'object';
      viewId: string;
      nativeNamespace: string;
      objectId: string;
      objectVersion: string;
      range?: StructureByteRange;
    }
  | {
      kind: 'key';
      viewId: string;
      nativeNamespace: string;
      range: StructureTargetKeyRange;
      boundary: StructureCoverageVersion;
    }
  | { kind: 'namespace'; viewId: string; namespaceSnapshot: string; rootId: string; queryJson: StructureRunJson }
  | {
      kind: 'event';
      viewId: string;
      sequenceDomain: string;
      boundary: StructureCoverageVersion;
      first?: StructureRunU64;
      lastInclusive?: StructureRunU64;
      timeJson?: StructureRunJson;
      ordering: string;
    }
  | { kind: 'runtime'; viewId: string; snapshotId: string; stateKind: string; scope: StructureRuntimeScope };

export type StructureCoverageDetails =
  | {
      space: 'bytes';
      targetSize: StructureRunU64;
      requestedBytes: StructureRunU64;
      verifiedBytes: StructureRunU64;
      nativeHoleBytes: StructureRunU64;
      unknownBytes: StructureRunU64;
      unreadableBytes: StructureRunU64;
      requested: StructureByteRange[];
      verified: StructureByteRange[];
      nativeHoles: StructureByteRange[];
      unknown: StructureByteRange[];
      unreadable: StructureByteRange[];
    }
  | {
      space: 'namespace';
      context: StructureCoverageContext;
      rootId: string;
      querySha256: string;
      orderingId: string;
      verifiedObjects: StructureRunU64;
      verifiedPages: StructureRunU64;
      observedPages: StructureRunU64;
      verifiedEof: boolean;
      eofWitnessSha256?: string;
      nextCursor?: string;
    }
  | {
      space: 'keys';
      context: StructureCoverageContext;
      comparatorId: string;
      sortKeyEncodingId: string;
      orderingWitnessSha256: string;
      requested: StructureKeyRange[];
      verified: StructureKeyRange[];
      tombstones: StructureKeyRange[];
      unknown: StructureKeyRange[];
      unreadable: StructureKeyRange[];
    }
  | {
      space: 'events';
      context: StructureCoverageContext;
      sequenceDomain: string;
      nativeOrderingId: string;
      ordering: string;
      requested: StructureSequenceRange[];
      verified: StructureSequenceRange[];
      nativeGaps: StructureSequenceRange[];
      unknown: StructureSequenceRange[];
      unreadable: StructureSequenceRange[];
      eventClock?: StructureCoverageClock;
      observationClock?: StructureCoverageClock;
      receiptClock?: StructureCoverageClock;
    }
  | {
      space: 'runtime';
      context: StructureCoverageContext;
      snapshotId: string;
      requestedComponents: StructureRunU64;
      capturedComponents: StructureRunU64;
      notCapturedComponents: StructureRunU64;
      unavailableComponents: StructureRunU64;
      unknownComponents: StructureRunU64;
      requested: StructureRuntimeComponent[];
      captured: StructureRuntimeComponent[];
      notCaptured: StructureRuntimeComponent[];
      unavailable: StructureRuntimeComponent[];
      unknown: StructureRuntimeComponent[];
    }
  | { space: 'unresolved'; selector: StructureCoverageSelector; selectorJson: StructureRunJson };

export interface StructureCoverageSummary {
  complete: boolean;
  hasProvenPortion: boolean;
  coverage: StructureCoverageDetails;
}
