import { isSourceCapabilityEligible } from '@/features/capability';
import type { CapabilityMatrix, DataSourceSummary } from '@/types/models';
import { CapabilityKind, CapabilityState } from '@/types/models';
import type { AnalysisDataSource } from './hooks/types';

const SUPPORTED_PLATFORMS = new Set(['windows', 'linux', 'android']);

/**
 * Sources eligible for the analysis workspace. Catalog readiness (matrix row
 * ready/partial) admits the source; platformFacts/artifacts rows are advisory
 * and never block entry, so running/partial extraction keeps existing results
 * viewable.
 */
export function selectAnalysisCandidates(
  dataSources: DataSourceSummary[] | undefined,
  matrix: CapabilityMatrix | undefined,
): AnalysisDataSource[] {
  return (dataSources ?? [])
    .filter((source) => {
      if (!SUPPORTED_PLATFORMS.has(source.platform)) {
        return false;
      }
      if (!isSourceCapabilityEligible(matrix, source.id, CapabilityKind.CATALOG)) {
        return false;
      }
      return true;
    })
    .map((source) => ({
      ...source,
      result: matrix?.sources.find(
        (row) =>
          row.dataSourceId === source.id &&
          row.capability === CapabilityKind.ARTIFACTS &&
          (row.state === CapabilityState.READY || row.state === CapabilityState.PARTIAL),
      )?.resultReceipt,
    }));
}
