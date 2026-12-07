import type { StorageRangePlan as WirePlan } from '@/gen/proto/meow/infrastructure/v1/storage_range_pb';
import type { StorageRangePlan } from '@/types/storageRange';

export function storageRangePlan(value: WirePlan): StorageRangePlan {
  if (!value.source || !value.plan) throw new Error('Storage range source and plan are required');
  return { ...value, source: value.source, plan: value.plan };
}
