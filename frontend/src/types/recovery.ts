import type {
  DeletedRecoveryContentRange as WireContentRange,
  DeletedRecoveryExport as WireExport,
} from '@/gen/proto/meow/recovery/deleted/v1/deleted_pb';
import type {
  recoveryCandidate,
  recoveryHashSearch,
  recoveryIssue,
  recoveryPage,
  recoveryRange,
  recoveryRun,
  recoveryScan,
} from '@/lib/api/recovery-codec';

export type RecoveryProvenanceRange = ReturnType<typeof recoveryRange>;
export type RecoveryIssue = ReturnType<typeof recoveryIssue>;
export type DeletedFileRecovery = ReturnType<typeof recoveryCandidate>;
export type DeletedRecoveryScan = ReturnType<typeof recoveryScan>;
export type DeletedRecoveryPage = ReturnType<typeof recoveryPage>;
export type DeletedRecoveryHashSearch = ReturnType<typeof recoveryHashSearch>;
export type DeletedRecoveryRun = ReturnType<typeof recoveryRun>;
export type DeletedRecoveryFailure = DeletedRecoveryRun['failures'][number];
export type DeletedRecoveryContentRange = Omit<WireContentRange, '$typeName'>;
export type DeletedRecoveryExport = Omit<WireExport, '$typeName'>;
export type RecoveryScanState = DeletedRecoveryScan['state'];
export type RecoveryCompleteness = DeletedFileRecovery['completeness'];
export type RecoveryAllocationState = DeletedFileRecovery['allocationState'];
export type RecoveryIssueSeverity = RecoveryIssue['severity'];
export type RecoveryHashAlgorithm = DeletedRecoveryHashSearch['algorithm'];
