import {
  RecoveryAllocationState,
  RecoveryCompleteness,
  RecoveryHashAlgorithm,
  RecoveryIssueSeverity,
  RecoveryScanState,
  type DeletedFileRecovery,
  type DeletedRecoveryHashSearch,
  type DeletedRecoveryPage,
  type DeletedRecoveryRun,
  type DeletedRecoveryScan,
  type RecoveryIssue,
  type RecoveryProvenanceRange,
} from '@/gen/proto/meow/recovery/deleted/v1/deleted_pb';

function allocation(value: RecoveryAllocationState) {
  switch (value) {
    case RecoveryAllocationState.UNVERIFIED:
      return 'unverified' as const;
    case RecoveryAllocationState.FREE:
      return 'free' as const;
    case RecoveryAllocationState.ALLOCATED:
      return 'allocated' as const;
    case RecoveryAllocationState.PARTIALLY_OVERWRITTEN:
      return 'partially_overwritten' as const;
    default:
      throw new Error('recovery allocation state is unspecified');
  }
}

function completeness(value: RecoveryCompleteness) {
  switch (value) {
    case RecoveryCompleteness.METADATA_ONLY:
      return 'metadata_only' as const;
    case RecoveryCompleteness.PARTIAL:
      return 'partial' as const;
    case RecoveryCompleteness.COMPLETE:
      return 'complete' as const;
    default:
      throw new Error('recovery completeness is unspecified');
  }
}

function scanState(value: RecoveryScanState) {
  switch (value) {
    case RecoveryScanState.COMPLETE:
      return 'complete' as const;
    case RecoveryScanState.PARTIAL:
      return 'partial' as const;
    case RecoveryScanState.FAILED:
      return 'failed' as const;
    default:
      throw new Error('recovery scan state is unspecified');
  }
}

function issueSeverity(value: RecoveryIssueSeverity) {
  switch (value) {
    case RecoveryIssueSeverity.INFO:
      return 'info' as const;
    case RecoveryIssueSeverity.WARNING:
      return 'warning' as const;
    case RecoveryIssueSeverity.ERROR:
      return 'error' as const;
    default:
      throw new Error('recovery issue severity is unspecified');
  }
}

function hashAlgorithm(value: RecoveryHashAlgorithm) {
  switch (value) {
    case RecoveryHashAlgorithm.MD5:
      return 'md5' as const;
    case RecoveryHashAlgorithm.SHA1:
      return 'sha1' as const;
    case RecoveryHashAlgorithm.SHA256:
      return 'sha256' as const;
    default:
      throw new Error('recovery hash algorithm is unspecified');
  }
}

export function recoveryRange({ $typeName: _typeName, ...value }: RecoveryProvenanceRange) {
  return { ...value, allocationState: allocation(value.allocationState) };
}

export function recoveryIssue({ $typeName: _typeName, ...value }: RecoveryIssue) {
  return { ...value, severity: issueSeverity(value.severity) };
}

export function recoveryCandidate({ $typeName: _typeName, ...value }: DeletedFileRecovery) {
  return {
    ...value,
    completeness: completeness(value.completeness),
    allocationState: allocation(value.allocationState),
    provenanceRanges: value.provenanceRanges.map(recoveryRange),
  };
}

export function recoveryScan({ $typeName: _typeName, ...value }: DeletedRecoveryScan) {
  return { ...value, state: scanState(value.state), issues: value.issues.map(recoveryIssue) };
}

export function recoveryPage({ $typeName: _typeName, ...value }: DeletedRecoveryPage) {
  if (!value.scan) throw new Error('recovery page has no scan');
  return {
    ...value,
    scan: recoveryScan(value.scan),
    recoveries: value.recoveries.map(recoveryCandidate),
  };
}

export function recoveryHashSearch({ $typeName: _typeName, ...value }: DeletedRecoveryHashSearch) {
  return {
    ...value,
    algorithm: hashAlgorithm(value.algorithm),
    matches: value.matches.map(recoveryCandidate),
  };
}

export function recoveryRun({ $typeName: _typeName, ...value }: DeletedRecoveryRun) {
  return {
    ...value,
    scans: value.scans.map(recoveryScan),
    failures: value.failures.map(({ $typeName: _typeName, ...failure }) => failure),
  };
}
