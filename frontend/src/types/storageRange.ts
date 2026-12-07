import type {
  GetStorageRangePlanRequest,
  StorageRangePlan as Plan,
} from '@/gen/proto/meow/infrastructure/v1/storage_range_pb';

export type StorageRangePlanRequest = Omit<GetStorageRangePlanRequest, '$typeName'>;
export type StorageRangePlan = Omit<Plan, '$typeName' | 'source' | 'plan'> & {
  source: NonNullable<Plan['source']>;
  plan: NonNullable<Plan['plan']>;
};
