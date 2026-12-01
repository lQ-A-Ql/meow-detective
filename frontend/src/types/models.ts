// Compatibility facade: re-export all per-domain types so existing
// `import { ... } from '@/types/models'` (or relative imports) keep working.

export * from './common';
export * from './events';
export * from './case';
export * from './dataSource';
export * from './analysis';
export * from './analysisRegistry';
export * from './registryBrowser';
export * from './analysisBrowser';
export * from './analysisEmail';
export * from './eventLog';
export * from './linuxArtifacts';
export * from './linuxCluster';
export * from './pluginArtifacts';
export * from './governance';
export * from './files';
export * from './digest';
export * from './recovery';
export * from './viewer';
export * from './timeline';
export * from './search';
export * from './artifacts';
export * from './jobs';
export * from './taskProgress';
export * from './reports';
export * from './import';
export * from './mcpHost';
export * from './graph';
export * from './notebook';
export * from './batch';
export * from './capability';
export * from './mount';
export * from './emulation';
export * from './ledger';
export * from './infrastructure';
export * from './evidenceLineage';

export interface StorageRangePlanRequest {
  sourceId: string;
  start: string;
  length: string;
}

export interface StorageRangePlan {
  sourceId: string;
  sourceRevision: string;
  planJson: string;
}
