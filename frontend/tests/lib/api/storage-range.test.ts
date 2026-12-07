import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, expectTypeOf, it } from 'vitest';
import {
  GetStorageRangePlanRequestSchema,
  StorageRangePlanSchema,
} from '@/gen/proto/meow/infrastructure/v1/storage_range_pb';
import { AddressSpace } from '@/gen/proto/meow/structure/operations/v1/operations_pb';
import { storageRangePlan } from '@/lib/api/storage-range-codec';
import type { StorageRangePlanRequest } from '@/types/storageRange';

describe('storage range binary protocol', () => {
  it('preserves range integers above the JavaScript safe integer limit', () => {
    const request: StorageRangePlanRequest = {
      caseId: 'case',
      sourceId: 'registered-source',
      start: 9_007_199_254_740_993n,
      length: 4096n,
    };
    const decoded = fromBinary(
      GetStorageRangePlanRequestSchema,
      toBinary(GetStorageRangePlanRequestSchema, create(GetStorageRangePlanRequestSchema, request)),
    );
    expect(decoded.start).toBe(request.start);
    expect(decoded.length).toBe(request.length);
    expectTypeOf(decoded.start).toEqualTypeOf<bigint>();
  });

  it('decodes the complete structured plan and backing source identity', () => {
    const source = { caseId: 'case', sourceId: 'source', revision: 18_446_744_073_709_551_615n };
    const range = { start: 9_007_199_254_740_993n, length: 4096n };
    const encoded = create(StorageRangePlanSchema, {
      source,
      plan: {
        viewId: 'view',
        targetId: 'target',
        rootOperationId: 'root',
        operations: [
          {
            id: 'root',
            viewId: 'view',
            outputSpace: AddressSpace.PHYSICAL_BYTE,
            outputRange: range,
            operation: {
              case: 'readBackingRange',
              value: {
                backing: {
                  capture: { source, acquisitionId: 'capture' },
                  instanceId: 'instance',
                  changeToken: 'change-token',
                },
                range,
              },
            },
          },
        ],
      },
    });
    const decoded = storageRangePlan(fromBinary(StorageRangePlanSchema, toBinary(StorageRangePlanSchema, encoded)));
    expect(decoded.source.revision).toBe(source.revision);
    const operation = decoded.plan.operations[0];
    expect(operation.outputRange?.start).toBe(range.start);
    expect(operation.operation.case).toBe('readBackingRange');
    if (operation.operation.case !== 'readBackingRange') throw new Error('Expected backing range operation');
    expect(operation.operation.value.backing?.capture?.source?.revision).toBe(source.revision);
    expect(operation.operation.value.backing?.changeToken).toBe('change-token');
  });

  it('rejects responses without the source or operation plan', () => {
    expect(() => storageRangePlan(create(StorageRangePlanSchema))).toThrow();
    expect(() =>
      storageRangePlan(
        create(StorageRangePlanSchema, {
          source: { caseId: 'case', sourceId: 'source', revision: 1n },
        }),
      ),
    ).toThrow();
  });
});
