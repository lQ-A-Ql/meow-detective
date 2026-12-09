import type { AnalysisExtractionPageRequest, DataSourceSummary } from '@/types/models';
import type { ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export type AnalysisSource = Pick<DataSourceSummary, 'id' | 'platform'> & { result?: ReceiptRef };
export type AnalysisDataSource = DataSourceSummary & { result?: ReceiptRef };

export type OptionalAnalysisPageRequest = Omit<Partial<AnalysisExtractionPageRequest>, 'dataSourceId'> & {
  source?: AnalysisSource;
};
