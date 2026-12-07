import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { SourceRevisionRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import { EvidenceBindingSchema } from '@/gen/proto/meow/evidence/v1/binding_pb';
import {
  DictionaryAttackSchema,
  DictionaryBackend,
  DictionaryPhase,
  DictionaryTaskRequestSchema,
  VolumeRequestSchema,
} from '@/gen/proto/meow/bitlocker/v1/bitlocker_pb';
import { bitLockerDictionary, requireBitLockerBinding } from '@/lib/api/bitlocker-codec';
import { bitLockerQueryKey } from '@/features/files/bitlocker';

const revision = create(SourceRevisionRefSchema, {
  caseId: 'case',
  sourceId: 'source',
  revision: 9_007_199_254_740_993n,
});

function binding() {
  return create(EvidenceBindingSchema, {
    capture: { source: revision, acquisitionId: 'capture' },
    scopeFingerprint: new Uint8Array(32),
    generationIdentity: 'physical',
    dependencies: [revision],
  });
}

describe('BitLocker versioned Protobuf requests', () => {
  it('separates source versions using exact decimal cache keys', () => {
    const original = bitLockerQueryKey({ sourceRevision: revision, partitionIndex: 2 }, 'volume');
    const replacement = bitLockerQueryKey(
      {
        sourceRevision: { ...revision, revision: revision.revision + 1n },
        partitionIndex: 2,
      },
      'volume',
    );
    expect(original).not.toEqual(replacement);
    expect(original).toContain('9007199254740993');
    expect(() => JSON.stringify(original)).not.toThrow();
    expect(bitLockerQueryKey({ sourceRevision: revision, partitionIndex: 2 }, 'dictionary')).not.toEqual(original);
  });
  it('preserves the complete source revision through volume and task requests', () => {
    const volume = create(VolumeRequestSchema, { sourceRevision: revision, partitionIndex: 2 });
    const decoded = fromBinary(VolumeRequestSchema, toBinary(VolumeRequestSchema, volume));
    expect(decoded.sourceRevision?.revision).toBe(9_007_199_254_740_993n);
    const task = create(DictionaryTaskRequestSchema, { sourceRevision: revision, taskId: 'attempt-2' });
    expect(fromBinary(DictionaryTaskRequestSchema, toBinary(DictionaryTaskRequestSchema, task)).taskId).toBe(
      'attempt-2',
    );
  });

  it('rejects absent bindings and mismatched cases, sources and revisions', () => {
    expect(() => requireBitLockerBinding(undefined, revision)).toThrow();
    for (const expected of [
      { ...revision, caseId: 'other-case' },
      { ...revision, sourceId: 'other-source' },
      { ...revision, revision: revision.revision - 1n },
    ]) {
      expect(() => requireBitLockerBinding(binding(), expected)).toThrow();
    }
    expect(requireBitLockerBinding(binding(), revision).capture?.source?.revision).toBe(revision.revision);
  });

  it('retains task identity and validates the complete state enumeration', () => {
    for (const phase of [
      DictionaryPhase.QUEUED,
      DictionaryPhase.RUNNING,
      DictionaryPhase.CANCELLING,
      DictionaryPhase.FOUND,
      DictionaryPhase.EXHAUSTED,
      DictionaryPhase.CANCELLED,
      DictionaryPhase.FAILED,
    ]) {
      const input = create(DictionaryAttackSchema, {
        binding: binding(),
        taskId: 'attempt-2',
        partitionIndex: 2,
        phase,
        backend: DictionaryBackend.GPU,
        testedCandidates: (1n << 64n) - 1n,
      });
      const decoded = fromBinary(DictionaryAttackSchema, toBinary(DictionaryAttackSchema, input));
      const state = bitLockerDictionary(decoded, revision);
      expect(state.taskId).toBe('attempt-2');
      expect(state.backend).toBe('gpu');
      expect(state.testedCandidates).toBe((1n << 64n) - 1n);
    }
    expect(() =>
      bitLockerDictionary(
        create(DictionaryAttackSchema, {
          binding: binding(),
          phase: DictionaryPhase.UNSPECIFIED,
          backend: DictionaryBackend.CPU,
        }),
        revision,
      ),
    ).toThrow();
  });
});
