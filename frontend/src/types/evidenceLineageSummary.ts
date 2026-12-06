import type { StructureCoverageSummary } from './structureCoverage';
import type { EvidenceLineageRelation } from './evidenceLineage';

export type EvidenceLineageKind =
  | 'source_revision'
  | 'observation'
  | 'object_version'
  | 'file'
  | 'artifact'
  | 'timeline'
  | 'finding'
  | 'report'
  | 'receipt'
  | 'assertion'
  | 'target';

export interface EvidenceLineageReference {
  referenceJson: string;
  kind: EvidenceLineageKind;
  caseId: string;
  sourceId?: string;
  revision?: string;
  generation?: string;
  localId?: string;
  observationId?: string;
  objectVersionId?: string;
  assertionVersionId?: string;
  receiptId?: string;
}

export type EvidenceLineageScopeKind = 'subject' | 'bytes' | 'namespace' | 'keys' | 'events' | 'runtime' | 'relation';

export interface EvidenceLineageScope {
  space: EvidenceLineageScopeKind;
  targetSize?: string;
  ranges: { start: string; length: string }[];
  name?: string;
  selectorSha256?: string;
}

export type EvidenceLineageConfidence = 'candidate' | 'corroborated' | 'proven' | 'conflicted';

export interface EvidenceLineageFactSummary {
  subject: EvidenceLineageReference;
  predicate: string;
  confidence: EvidenceLineageConfidence;
  scope: EvidenceLineageScope;
  nativeVersions: string[];
  assessmentRule: string;
  parserId: string;
  parserVersion: string;
  policyVersion: string;
}

export type EvidenceLineageSupportSemantics =
  | { kind: 'all_required' }
  | { kind: 'selected_replica'; selected: EvidenceLineageReference; selectionWitnessSha256: string }
  | {
      kind: 'native_recovery';
      algorithmId: string;
      algorithmVersion: string;
      parametersSha256: string;
      versionWitnessSha256: string;
      versionConditions: string[];
    };

export interface EvidenceLineageSupportGroup {
  groupId: string;
  scope: EvidenceLineageScope;
  semantics: EvidenceLineageSupportSemantics;
  memberCount: string;
}

export interface EvidenceLineageSupportMember {
  role: string;
  scope: EvidenceLineageScope;
  slot?: number;
}

export interface EvidenceLineageSupportSummary {
  linkId: string;
  assertionVersionId: string;
  relation: EvidenceLineageRelation;
  subject: EvidenceLineageReference;
  input: EvidenceLineageReference;
  required: boolean;
  group?: EvidenceLineageSupportGroup;
  member?: EvidenceLineageSupportMember;
}

export type EvidenceLineageVerificationKind =
  | 'content_digest'
  | 'native_checksum'
  | 'range_coverage'
  | 'namespace_coverage'
  | 'key_coverage'
  | 'event_coverage'
  | 'runtime_coverage'
  | 'metadata_analysis'
  | 'native_consistency'
  | 'semantic_relation'
  | 'ledger_consistency';

export interface EvidenceLineageExecutionSummary {
  linkId: string;
  subject: EvidenceLineageReference;
  runId: string;
  workKey: string;
  attemptId: string;
  receiptId: string;
  verificationKind: EvidenceLineageVerificationKind;
  scope: EvidenceLineageScope;
  coverage?: StructureCoverageSummary;
}

export type EvidenceLineageUnavailableReason =
  | 'source_deleted'
  | 'revision_changed'
  | 'generation_unavailable'
  | 'receipt_missing'
  | 'receipt_mismatch'
  | 'version_conflict'
  | 'legacy_unlinked'
  | 'required_input_unavailable'
  | 'not_captured'
  | 'parser_changed'
  | 'policy_changed'
  | 'native_version_changed';

export type EvidenceLineageAvailability =
  | { status: 'available' }
  | {
      status: 'unavailable';
      gaps: { subject: EvidenceLineageReference; reason: EvidenceLineageUnavailableReason }[];
    };

export interface EvidenceLineageNodeSummary {
  reference: EvidenceLineageReference;
  availability: EvidenceLineageAvailability;
}
