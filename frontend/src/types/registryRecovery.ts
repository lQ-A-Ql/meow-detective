import type { LogProvenance, Recovery } from '@/gen/proto/meow/registry/browser/v1/browser_pb';

export type RegistryRecoveryStatus = 'notNeeded' | 'recovered' | 'partial' | 'failed';
export type RegistryLogSlot = 'log1' | 'log2';
export type RegistryLogFormat = 'hvle' | 'dirt';
export type RegistryLogStatus =
  | 'applied'
  | 'notNeeded'
  | 'stale'
  | 'invalid'
  | 'unavailable'
  | 'duplicate'
  | 'notSelected'
  | 'missing'
  | 'ambiguous'
  | 'locked'
  | 'tooLarge';
export type RegistryLogProvenance = Omit<LogProvenance, '$typeName' | 'slot' | 'status' | 'format'> & {
  slot: RegistryLogSlot;
  status: RegistryLogStatus;
  format?: RegistryLogFormat;
};
export type RegistryRecovery = Omit<Recovery, '$typeName' | 'status' | 'logs'> & {
  status: RegistryRecoveryStatus;
  logs: RegistryLogProvenance[];
};
