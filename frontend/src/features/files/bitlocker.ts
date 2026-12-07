import type { DataSourcePartition } from '@/types/models';

export interface BitLockerTarget {
  sourceRevision: import('@/gen/proto/meow/common/v1/identity_pb').SourceRevisionRef;
  partitionIndex: number;
}

export function bitLockerQueryKey(target: BitLockerTarget, operation: 'volume' | 'dictionary') {
  const revision = target.sourceRevision;
  return [
    'bitlocker',
    operation,
    revision.caseId,
    revision.sourceId,
    revision.revision.toString(),
    target.partitionIndex,
  ] as const;
}

export function isBitLockerPartition(partition?: DataSourcePartition): boolean {
  if (!partition) {
    return false;
  }
  return [partition.kindLabel, partition.filesystem, partition.status]
    .filter(Boolean)
    .some((value) => value!.toLowerCase().includes('bitlocker'));
}
