import type * as Wire from '@/gen/proto/meow/analysis/v1/governance_pb';
import type { Projected } from '@/lib/api/analysis-projection';
import type { DataSourceSummary } from './dataSource';
export type VerificationChainStatus = Projected<Wire.VerificationChainStatus>;
export type VerificationGuaranteeLevel = VerificationChainStatus['guaranteeLevel'];
export type SupportMaturity = VerificationChainStatus['maturity'];
export type VerificationResult = VerificationChainStatus['result'];
export type ParserSupportMatrixSummary = Projected<Wire.ParserSupportMatrixSummary>;
export type ParserSupportMatrixEntry = Projected<Wire.ParserSupportMatrixEntry>;
export type KnownLimitation = Projected<Wire.KnownLimitation>;
export type KnownLimitationStatus = KnownLimitation['status'];
export type BenchmarkSnapshot = Projected<Wire.BenchmarkSnapshot>;
export type BenchmarkRequiredCheck = Projected<Wire.BenchmarkRequiredCheck>;
export type BenchmarkRequirementStatus = BenchmarkRequiredCheck['status'];
export type BenchmarkSummary = Projected<Wire.BenchmarkSummary>;
export type SecurityAuditSummary = Projected<Wire.SecurityAuditSummary>;
export type SecurityAuditEntry = Projected<Wire.SecurityAuditEntry>;
export type ErrorTaxonomyEntry = Projected<Wire.ErrorTaxonomyEntry>;
export type ReleaseGateEntry = Projected<Wire.ReleaseGateEntry>;
export type ReleaseGateStatus = ReleaseGateEntry['status'];
export type ReleaseScoreBreakdownEntry = Projected<Wire.ReleaseScoreBreakdownEntry>;
export type ReleaseScorecard = Projected<Wire.ReleaseScorecard>;
export type CorrelationFamilyCoverage = Projected<Wire.CorrelationFamilyCoverage>;
export type CorrelationCoverageStatus = CorrelationFamilyCoverage['status'];
export type GovernanceRuntimeSignals = Projected<Wire.GovernanceRuntimeSignals>;
export type GovernanceFactSource = Projected<Wire.GovernanceFactSource>;
export type GovernanceRuntimeCheck = Projected<Wire.GovernanceRuntimeCheck>;
export type GovernanceRuntimeResults = Projected<Wire.GovernanceRuntimeResults>;
export type GovernanceRuntimeSubcheck = Projected<Wire.GovernanceRuntimeSubcheck>;
export type V3GovernanceSnapshot = Projected<Wire.GovernanceSnapshot>;
export type V2GovernanceSnapshot = Pick<
  V3GovernanceSnapshot,
  | 'generatedAt'
  | 'factSources'
  | 'runtimeResults'
  | 'verificationChains'
  | 'supportMatrix'
  | 'supportMatrixEntries'
  | 'knownLimitations'
  | 'benchmark'
  | 'security'
  | 'errorTaxonomyEntries'
  | 'releaseGates'
  | 'releaseScorecard'
  | 'runtimeSignals'
>;
export type PlatformCoverage = Projected<Wire.PlatformCoverage>;
export type BatchStatus = Projected<Wire.BatchStatus>;
export type CorrelationOverview = Projected<Wire.CorrelationOverview>;
export type CaseOverviewSnapshot = Omit<Projected<Wire.CaseOverview>, 'dataSources'> & {
  dataSources: DataSourceSummary[];
};
