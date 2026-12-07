import type { DataSourceSummary as ProtoSource } from '@/gen/proto/meow/sources/v1/sources_pb';
import type { DataSourceSummary } from '@/types/dataSource';
import { runReference } from './structure-codec';
export { runReference } from './structure-codec';

export function sourceSummary(value: ProtoSource): DataSourceSummary {
  if (value.platform !== 'windows' && value.platform !== 'linux' && value.platform !== 'android') {
    throw new Error('Unknown data source platform');
  }
  return { ...value, platform: value.platform, structureRun: value.structureRun && runReference(value.structureRun) };
}
