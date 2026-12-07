import {
  CoverageStatus,
  HiveReadState,
  HiveView,
  ItemReadState,
  LogFormat,
  LogSlot,
  LogStatus,
  OverlaySource,
  RecoveryStatus,
  ValueDecodeStatus,
  type BrowserSource as WireSource,
  type Coverage as WireCoverage,
  type HiveDescriptor as WireHive,
  type HivePage as WireHivePage,
  type HiveSession as WireSession,
  type KeyMetadata as WireKey,
  type KeyPage as WireKeyPage,
  type LogProvenance as WireLog,
  type Recovery as WireRecovery,
  type SearchHit as WireSearchHit,
  type SearchLocation as WireSearchLocation,
  type SearchPage as WireSearchPage,
  type ValueMetadata as WireValue,
  type ValuePage as WireValuePage,
  type ValueRange as WireValueRange,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import type {
  RegistryBrowserCoverage,
  RegistryBrowserSource,
  RegistryHiveDescriptor,
  RegistryHivePage,
  RegistryHiveReadState,
  RegistryHiveSession,
  RegistryHiveView,
  RegistryItemReadState,
  RegistryKeyMetadata,
  RegistryLogFormat,
  RegistryLogProvenance,
  RegistryLogSlot,
  RegistryLogStatus,
  RegistryOverlaySource,
  RegistryRecovery,
  RegistryRecoveryStatus,
  RegistrySearchHit,
  RegistrySearchLocation,
  RegistrySearchPage,
  RegistrySubkeyPage,
  RegistryValueDecodeStatus,
  RegistryValueMetadata,
  RegistryValuePage,
  RegistryValueRange,
} from '@/types/registryBrowser';
import { requireFileReference } from '@/lib/evidence-reference';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';

function required<Value>(value: Value | undefined, field: string): Value {
  if (value === undefined) throw new Error(`Registry ${field} is required`);
  return value;
}

function revision(value: SourceRevisionRef | undefined): SourceRevisionRef {
  const source = required(value, 'source revision');
  if (!source.caseId || !source.sourceId || source.revision === 0n) {
    throw new Error('Registry source revision is incomplete');
  }
  return source;
}

function hiveView(value: HiveView): RegistryHiveView {
  switch (value) {
    case HiveView.BASE:
      return 'base';
    case HiveView.RECOVERED:
      return 'recovered';
    default:
      throw new Error('registry hive view is unspecified');
  }
}

function hiveReadState(value: HiveReadState): RegistryHiveReadState {
  switch (value) {
    case HiveReadState.CANDIDATE:
      return 'candidate';
    case HiveReadState.READABLE:
      return 'readable';
    case HiveReadState.LOCKED:
      return 'locked';
    case HiveReadState.UNSUPPORTED:
      return 'unsupported';
    case HiveReadState.CORRUPT:
      return 'corrupt';
    default:
      throw new Error('registry hive read state is unspecified');
  }
}

function itemReadState(value: ItemReadState): RegistryItemReadState {
  switch (value) {
    case ItemReadState.READABLE:
      return 'readable';
    case ItemReadState.DEFERRED:
      return 'deferred';
    case ItemReadState.UNSUPPORTED:
      return 'unsupported';
    case ItemReadState.CORRUPT:
      return 'corrupt';
    default:
      throw new Error('registry item read state is unspecified');
  }
}

function overlay(value: OverlaySource): RegistryOverlaySource {
  switch (value) {
    case OverlaySource.BASE:
      return 'base';
    case OverlaySource.RECOVERED:
      return 'recovered';
    case OverlaySource.MERGED:
      return 'merged';
    default:
      throw new Error('registry overlay source is unspecified');
  }
}

function coverageStatus(value: CoverageStatus): RegistryBrowserCoverage['status'] {
  switch (value) {
    case CoverageStatus.COMPLETE:
      return 'complete';
    case CoverageStatus.PARTIAL:
      return 'partial';
    default:
      throw new Error('registry coverage status is unspecified');
  }
}

function recoveryStatus(value: RecoveryStatus): RegistryRecoveryStatus {
  switch (value) {
    case RecoveryStatus.NOT_NEEDED:
      return 'notNeeded';
    case RecoveryStatus.RECOVERED:
      return 'recovered';
    case RecoveryStatus.PARTIAL:
      return 'partial';
    case RecoveryStatus.FAILED:
      return 'failed';
    default:
      throw new Error('registry recovery status is unspecified');
  }
}

function logSlot(value: LogSlot): RegistryLogSlot {
  if (value === LogSlot.LOG1) return 'log1';
  if (value === LogSlot.LOG2) return 'log2';
  throw new Error('registry log slot is unspecified');
}

function logFormat(value: LogFormat): RegistryLogFormat {
  if (value === LogFormat.HVLE) return 'hvle';
  if (value === LogFormat.DIRT) return 'dirt';
  throw new Error('registry log format is unspecified');
}

function logStatus(value: LogStatus): RegistryLogStatus {
  const names: Partial<Record<LogStatus, RegistryLogStatus>> = {
    [LogStatus.APPLIED]: 'applied',
    [LogStatus.NOT_NEEDED]: 'notNeeded',
    [LogStatus.STALE]: 'stale',
    [LogStatus.INVALID]: 'invalid',
    [LogStatus.UNAVAILABLE]: 'unavailable',
    [LogStatus.DUPLICATE]: 'duplicate',
    [LogStatus.NOT_SELECTED]: 'notSelected',
    [LogStatus.MISSING]: 'missing',
    [LogStatus.AMBIGUOUS]: 'ambiguous',
    [LogStatus.LOCKED]: 'locked',
    [LogStatus.TOO_LARGE]: 'tooLarge',
  };
  const result = names[value];
  if (!result) throw new Error('registry log status is unspecified');
  return result;
}

function decodeStatus(value: ValueDecodeStatus): RegistryValueDecodeStatus {
  switch (value) {
    case ValueDecodeStatus.DECODED:
      return 'decoded';
    case ValueDecodeStatus.RAW_ONLY:
      return 'rawOnly';
    case ValueDecodeStatus.PARTIAL:
      return 'partial';
    default:
      throw new Error('registry value decode status is unspecified');
  }
}

function source(value: WireSource): RegistryBrowserSource {
  return {
    caseId: value.caseId,
    dataSourceId: value.dataSourceId,
    fileId: value.fileId,
    sourceRevision: revision(value.sourceRevision),
    inputFingerprint: value.inputFingerprint,
    view: hiveView(value.view),
  };
}

function coverage(value: WireCoverage): RegistryBrowserCoverage {
  return {
    declaredCount: value.declaredCount,
    returnedCount: value.returnedCount,
    skippedCount: value.skippedCount,
    status: coverageStatus(value.status),
  };
}

export function hive(value: WireHive): RegistryHiveDescriptor {
  return {
    fileRef: requireFileReference(value.fileRef),
    fileId: value.fileId,
    dataSourceId: value.dataSourceId,
    name: value.name,
    evidencePath: value.evidencePath,
    byteLength: value.byteLength,
    readState: hiveReadState(value.readState),
    partitionIndex: value.partitionIndex,
    profileLabel: value.profileLabel,
  };
}

export function key(value: WireKey): RegistryKeyMetadata {
  return {
    keyId: value.keyId,
    path: value.path,
    name: value.name,
    cellOffset: value.cellOffset,
    subkeyCount: value.subkeyCount,
    valueCount: value.valueCount,
    readState: itemReadState(value.readState),
    overlaySource: overlay(value.overlaySource),
    lastWriteFiletime: value.lastWriteFiletime,
  };
}

export function valueMetadata(value: WireValue): RegistryValueMetadata {
  return {
    valueId: value.valueId,
    name: value.name,
    typeCode: value.typeCode,
    typeName: value.typeName,
    byteLength: value.byteLength,
    preview: value.preview,
    cellOffset: value.cellOffset,
    readState: itemReadState(value.readState),
    overlaySource: overlay(value.overlaySource),
    dataOverlaySource: overlay(value.dataOverlaySource),
  };
}

function log(value: WireLog): RegistryLogProvenance {
  return {
    slot: logSlot(value.slot),
    status: logStatus(value.status),
    appliedEntries: value.appliedEntries,
    appliedPages: value.appliedPages,
    fileId: value.fileId,
    evidencePath: value.evidencePath,
    byteLength: value.byteLength,
    sha256: value.sha256,
    format: value.format === undefined ? undefined : logFormat(value.format),
    firstSequence: value.firstSequence,
    lastSequence: value.lastSequence,
    diagnosticCode: value.diagnosticCode,
  };
}

function recovery(value: WireRecovery): RegistryRecovery {
  return {
    status: recoveryStatus(value.status),
    baseSha256: value.baseSha256,
    basePrimarySequence: value.basePrimarySequence,
    baseSecondarySequence: value.baseSecondarySequence,
    baseChecksumValid: value.baseChecksumValid,
    appliedEntries: value.appliedEntries,
    appliedPages: value.appliedPages,
    logs: value.logs.map(log),
    diagnosticCodes: value.diagnosticCodes,
    resultSha256: value.resultSha256,
    resultSequence: value.resultSequence,
  };
}

export function hivePage(value: WireHivePage): RegistryHivePage {
  return {
    sourceRevision: revision(value.sourceRevision),
    inputFingerprint: value.inputFingerprint,
    hives: value.hives.map(hive),
    coverage: coverage(required(value.coverage, 'coverage')),
    diagnostics: value.diagnostics,
    nextCursor: value.nextCursor,
  };
}

export function hiveSession(value: WireSession): RegistryHiveSession {
  return {
    fileRef: requireFileReference(value.fileRef),
    sessionId: value.sessionId,
    source: source(required(value.source, 'source')),
    hive: hive(required(value.hive, 'hive')),
    rootKey: key(required(value.rootKey, 'root key')),
    expiresAt: value.expiresAt,
    diagnostics: value.diagnostics,
    recovery: value.recovery ? recovery(value.recovery) : undefined,
  };
}

export function keyPage(value: WireKeyPage): RegistrySubkeyPage {
  return {
    keys: value.keys.map(key),
    coverage: coverage(required(value.coverage, 'coverage')),
    diagnostics: value.diagnostics,
    nextCursor: value.nextCursor,
  };
}

export function valuePage(value: WireValuePage): RegistryValuePage {
  return {
    values: value.values.map(valueMetadata),
    coverage: coverage(required(value.coverage, 'coverage')),
    diagnostics: value.diagnostics,
    nextCursor: value.nextCursor,
  };
}

export function valueRange(value: WireValueRange): RegistryValueRange {
  return {
    valueId: value.valueId,
    offset: value.offset,
    totalLength: value.totalLength,
    bytes: value.bytes,
    eof: value.eof,
    decodeStatus: decodeStatus(value.decodeStatus),
    overlaySource: overlay(value.overlaySource),
    diagnostics: value.diagnostics,
    decodedText: value.decodedText,
  };
}

function searchHit(value: WireSearchHit): RegistrySearchHit {
  return {
    kind: value.kind,
    path: value.path,
    name: value.name,
    cellOffset: value.cellOffset,
    matchedField: value.matchedField,
    preview: value.preview,
    keyCellOffset: value.keyCellOffset,
    valueIndex: value.valueIndex,
    dataOffset: value.dataOffset,
    overlaySource: overlay(value.overlaySource),
    dataOverlaySource: overlay(value.dataOverlaySource),
  };
}

export function searchPage(value: WireSearchPage): RegistrySearchPage {
  return {
    hits: value.hits.map(searchHit),
    scannedKeys: value.scannedKeys,
    scannedValues: value.scannedValues,
    skippedCount: value.skippedCount,
    truncated: value.truncated,
    totalMatches: value.totalMatches,
    complete: value.complete,
  };
}

export function searchLocation(value: WireSearchLocation): RegistrySearchLocation {
  return {
    key: key(required(value.key, 'key')),
    value: value.value ? valueMetadata(value.value) : undefined,
    valuesCursor: value.valuesCursor,
  };
}
