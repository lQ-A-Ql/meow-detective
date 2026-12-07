import type { DataSourceSummary as ProtoSource, RunReference } from '@/gen/proto/meow/sources/v1/sources_pb';
import type { DataSourceSummary } from '@/types/dataSource';
import type { StructureRunSubmissionResult, StructureRunState } from '@/types/structureRun';

const runStates: ReadonlySet<string> = new Set([
  'queued',
  'running',
  'succeeded',
  'partial',
  'failed',
  'cancelled',
  'interrupted',
]);

export function runReference(value: RunReference): StructureRunSubmissionResult {
  if (!runStates.has(value.state)) throw new Error('Unknown structure run state');
  return { runId: value.runId, attemptId: value.attemptId, state: value.state as StructureRunState };
}

export function sourceSummary(value: ProtoSource): DataSourceSummary {
  if (value.platform !== 'windows' && value.platform !== 'linux' && value.platform !== 'android') {
    throw new Error('Unknown data source platform');
  }
  return { ...value, platform: value.platform, structureRun: value.structureRun && runReference(value.structureRun) };
}
