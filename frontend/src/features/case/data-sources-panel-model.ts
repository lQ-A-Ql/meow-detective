import type { TFunction } from 'i18next';
import type { DataSourceSummary } from '@/types/models';
import { orderDataSourcesByLineage } from './data-source-lineage-model';
import { createLinuxRootMountViewModel } from './linux-root-mount-view-model';

export function createDataSourcesPanelModel(sources: DataSourceSummary[] | undefined, t: TFunction) {
  const rows = orderDataSourcesByLineage(sources ?? []).map(({ source, depth }) => ({
    source,
    depth,
    linuxRootMounts: createLinuxRootMountViewModel(source, t),
    partitionCount: source.partitions?.length ?? 0,
  }));
  const derived = rows.filter(({ source }) => source.derivation).length;
  return { rows, roots: rows.length - derived, derived };
}

export type DataSourcesPanelModel = ReturnType<typeof createDataSourcesPanelModel>;
