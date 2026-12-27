import type * as Wire from '@/gen/proto/meow/analysis/v1/case_overview_pb';
import type * as Coverage from '@/gen/proto/meow/analysis/v1/coverage_pb';
import type { Projected } from '@/lib/api/analysis-projection';
import type { DataSourceSummary } from './dataSource';

export type CorrelationFamilyCoverage = Projected<Coverage.CorrelationFamilyCoverage>;
export type CorrelationCoverageStatus = CorrelationFamilyCoverage['status'];
export type PlatformCoverage = Projected<Wire.PlatformCoverage>;
export type BatchStatus = Projected<Wire.BatchStatus>;
export type CorrelationOverview = Projected<Wire.CorrelationOverview>;
export type CaseOverviewSnapshot = Omit<Projected<Wire.CaseOverview>, 'dataSources'> & {
  dataSources: DataSourceSummary[];
};
