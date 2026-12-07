import {
  DictionaryBackend,
  DictionaryPhase,
  type DictionaryAttack,
  type VolumeStatus,
} from '@/gen/proto/meow/bitlocker/v1/bitlocker_pb';
import type { BitLockerDictionaryAttack, BitLockerVolumeStatus } from '@/types/models';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import type { EvidenceBinding } from '@/gen/proto/meow/evidence/v1/binding_pb';

export function requireBitLockerBinding(
  binding: EvidenceBinding | undefined,
  expected: SourceRevisionRef,
): EvidenceBinding {
  const actual = binding?.capture?.source;
  if (
    !binding ||
    !actual ||
    !binding.capture?.acquisitionId ||
    binding.scopeFingerprint.length !== 32 ||
    !binding.generationIdentity ||
    actual.caseId !== expected.caseId ||
    actual.sourceId !== expected.sourceId ||
    actual.revision !== expected.revision
  ) {
    throw new Error('BitLocker evidence binding does not match the selected source');
  }
  return binding;
}

export function bitLockerVolume(value: VolumeStatus, expected: SourceRevisionRef): BitLockerVolumeStatus {
  requireBitLockerBinding(value.binding, expected);
  return {
    ...value,
    protectors: value.protectors.map((protector) => {
      if (!['clearKey', 'recoveryPassword', 'password', 'tpm', 'startupKey', 'unknown'].includes(protector.kind)) {
        throw new Error('BitLocker protector kind is invalid');
      }
      return { ...protector, kind: protector.kind as BitLockerVolumeStatus['protectors'][number]['kind'] };
    }),
    recoveryPasswordReconstruction: value.recoveryPasswordReconstruction
      ? recoveryPassword(value.recoveryPasswordReconstruction)
      : undefined,
  };
}

function recoveryPassword(
  value: NonNullable<VolumeStatus['recoveryPasswordReconstruction']>,
): NonNullable<BitLockerVolumeStatus['recoveryPasswordReconstruction']> {
  if (value.status !== 'recovered' && value.status !== 'unavailable')
    throw new Error('Recovery password reconstruction status is invalid');
  return { ...value, status: value.status };
}

export function bitLockerDictionary(value: DictionaryAttack, expected: SourceRevisionRef): BitLockerDictionaryAttack {
  requireBitLockerBinding(value.binding, expected);
  const phases = {
    [DictionaryPhase.QUEUED]: 'queued',
    [DictionaryPhase.RUNNING]: 'running',
    [DictionaryPhase.CANCELLING]: 'cancelling',
    [DictionaryPhase.FOUND]: 'found',
    [DictionaryPhase.EXHAUSTED]: 'exhausted',
    [DictionaryPhase.CANCELLED]: 'cancelled',
    [DictionaryPhase.FAILED]: 'failed',
  } as const;
  const backends = { [DictionaryBackend.CPU]: 'cpu', [DictionaryBackend.GPU]: 'gpu' } as const;
  const phase = phases[value.phase as keyof typeof phases];
  const backend = backends[value.backend as keyof typeof backends];
  if (!phase || !backend) throw new Error('BitLocker dictionary state is invalid');
  return { ...value, phase, backend };
}

export function bitLockerCatalog(
  value: import('@/gen/proto/meow/bitlocker/v1/bitlocker_pb').CatalogImport,
  expected: SourceRevisionRef,
): import('@/types/models').BitLockerCatalogImport {
  if (!value.volume) throw new Error('BitLocker catalog volume is required');
  return { ...value, volume: bitLockerVolume(value.volume, expected) };
}
