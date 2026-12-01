import type { DataSourceSummary } from '@/types/models';

export interface OrderedDataSource {
  source: DataSourceSummary;
  depth: number;
}

export function orderDataSourcesByLineage(sources: DataSourceSummary[]): OrderedDataSource[] {
  const byId = new Map(sources.map((source) => [source.id, source]));
  const depths = new Map<string, number>();
  const visiting = new Set<string>();

  const depthOf = (source: DataSourceSummary): number => {
    const known = depths.get(source.id);
    if (known !== undefined) return known;
    if (visiting.has(source.id)) return 0;
    visiting.add(source.id);
    const parents = (source.derivation?.parents ?? []).filter((parent) => byId.has(parent.dataSourceId));
    const depth = parents.length
      ? Math.min(8, 1 + Math.max(...parents.map((parent) => depthOf(byId.get(parent.dataSourceId)!))))
      : 0;
    visiting.delete(source.id);
    depths.set(source.id, depth);
    return depth;
  };

  return sources
    .map((source) => ({ source, depth: depthOf(source) }))
    .sort(
      (left, right) =>
        left.depth - right.depth ||
        left.source.name.localeCompare(right.source.name) ||
        left.source.id.localeCompare(right.source.id),
    );
}
