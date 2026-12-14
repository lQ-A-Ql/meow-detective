import type {
  BitLockerCatalogImport,
  BitLockerDictionaryAttack,
  BitLockerDictionaryBackend,
  BitLockerVolumeStatus,
} from '@/types/models';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import {
  VolumeRequestSchema,
  CredentialRequestSchema,
  MemoryUnlockRequestSchema,
  VolumeResponseSchema,
  CatalogImportResponseSchema,
  DictionaryStartRequestSchema,
  DictionaryResponseSchema,
  DictionaryOptionalResponseSchema,
  DictionaryCancelResponseSchema,
  DictionaryBackend,
  DictionaryTaskRequestSchema,
} from '@/gen/proto/meow/bitlocker/v1/bitlocker_pb';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';
import { bitLockerCatalog, bitLockerDictionary, bitLockerVolume } from './bitlocker-codec';

async function bitLockerVolumeCommand(
  command: string,
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    command,
    VolumeRequestSchema,
    { sourceRevision, partitionIndex },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function inspectBitLockerVolume(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.INSPECT_BITLOCKER_VOLUME, sourceRevision, partitionIndex);
}

export async function unlockBitLockerWithPassword(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  credential: string,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.UNLOCK_BITLOCKER_WITH_PASSWORD,
    CredentialRequestSchema,
    { sourceRevision, partitionIndex, credential },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function unlockBitLockerWithRecoveryPassword(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  credential: string,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.UNLOCK_BITLOCKER_WITH_RECOVERY_PASSWORD,
    CredentialRequestSchema,
    { sourceRevision, partitionIndex, credential },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function unlockBitLockerWithMemoryImage(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  memoryImagePath: string,
): Promise<BitLockerVolumeStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.UNLOCK_BITLOCKER_WITH_MEMORY_IMAGE,
    MemoryUnlockRequestSchema,
    { sourceRevision, partitionIndex, memoryImagePath },
    VolumeResponseSchema,
  );
  return bitLockerVolume(protobufValue(response.result), sourceRevision);
}

export async function importUnlockedBitLockerCatalog(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerCatalogImport> {
  const response = await apiClient.requestProto(
    COMMANDS.files.IMPORT_UNLOCKED_BITLOCKER_CATALOG,
    VolumeRequestSchema,
    { sourceRevision, partitionIndex },
    CatalogImportResponseSchema,
  );
  return bitLockerCatalog(protobufValue(response.result), sourceRevision);
}

export async function lockBitLockerVolume(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.LOCK_BITLOCKER_VOLUME, sourceRevision, partitionIndex);
}

export async function restorePersistedBitLockerKey(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.RESTORE_PERSISTED_BITLOCKER_KEY, sourceRevision, partitionIndex);
}

export async function forgetPersistedBitLockerKey(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerVolumeStatus> {
  return bitLockerVolumeCommand(COMMANDS.files.FORGET_PERSISTED_BITLOCKER_KEY, sourceRevision, partitionIndex);
}

export async function startBitLockerDictionaryAttack(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
  dictionaryPath: string,
  backend: BitLockerDictionaryBackend = 'cpu',
): Promise<BitLockerDictionaryAttack> {
  const response = await apiClient.requestProto(
    COMMANDS.files.START_BITLOCKER_DICTIONARY_ATTACK,
    DictionaryStartRequestSchema,
    {
      sourceRevision,
      partitionIndex,
      dictionaryPath,
      backend: backend === 'gpu' ? DictionaryBackend.GPU : DictionaryBackend.CPU,
    },
    DictionaryResponseSchema,
  );
  return bitLockerDictionary(protobufValue(response.result), sourceRevision);
}

export async function getBitLockerDictionaryAttackStatus(
  sourceRevision: SourceRevisionRef,
  partitionIndex: number,
): Promise<BitLockerDictionaryAttack | null> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_BITLOCKER_DICTIONARY_ATTACK_STATUS,
    VolumeRequestSchema,
    { sourceRevision, partitionIndex },
    DictionaryOptionalResponseSchema,
  );
  const value = protobufValue(response.result).value;
  return value ? bitLockerDictionary(value, sourceRevision) : null;
}

export async function cancelBitLockerDictionaryAttack(
  sourceRevision: SourceRevisionRef,
  taskId: string,
): Promise<boolean> {
  const response = await apiClient.requestProto(
    COMMANDS.files.CANCEL_BITLOCKER_DICTIONARY_ATTACK,
    DictionaryTaskRequestSchema,
    { sourceRevision, taskId },
    DictionaryCancelResponseSchema,
  );
  return protobufValue(response.result).cancelled;
}
