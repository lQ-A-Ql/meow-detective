import type { RegistryLogProvenance, RegistryRecovery } from '@/types/registryBrowser';
import { isApiErrorDto } from '@/lib/errors';

export function recoveryFailureDetails(error: unknown): RegistryRecovery | undefined {
  if (!isApiErrorDto(error) || error.code !== 'recoveryFailed') return undefined;
  const recovery = record(record(error.details).recovery);
  if (recovery.status !== 'failed') throw new Error('Registry recovery failure status is invalid');
  const logs = array(recovery.logs);
  if (logs.length > 2) throw new Error('Registry recovery log count exceeds its limit');
  return {
    status: 'failed',
    basePrimarySequence: uint32(recovery.basePrimarySequence),
    baseSecondarySequence: uint32(recovery.baseSecondarySequence),
    baseChecksumValid: boolean(recovery.baseChecksumValid),
    appliedEntries: uint32(recovery.appliedEntries),
    appliedPages: uint32(recovery.appliedPages),
    logs: logs.map(log),
    diagnosticCodes: array(recovery.diagnosticCodes).map(text),
    baseSha256: optional(recovery.baseSha256, text),
    resultSha256: optional(recovery.resultSha256, text),
    resultSequence: optional(recovery.resultSequence, uint32),
  };
}

function log(value: unknown): RegistryLogProvenance {
  const fields = record(value);
  return {
    slot: enumeration(fields.slot, ['log1', 'log2']),
    status: enumeration(fields.status, [
      'applied',
      'notNeeded',
      'stale',
      'invalid',
      'unavailable',
      'duplicate',
      'notSelected',
      'missing',
      'ambiguous',
      'locked',
      'tooLarge',
    ]),
    appliedEntries: uint32(fields.appliedEntries),
    appliedPages: uint32(fields.appliedPages),
    fileId: optional(fields.fileId, text),
    evidencePath: optional(fields.evidencePath, text),
    byteLength: optional(fields.byteLength, uint64),
    sha256: optional(fields.sha256, text),
    format: optional(fields.format, (value) => enumeration(value, ['hvle', 'dirt'])),
    firstSequence: optional(fields.firstSequence, uint32),
    lastSequence: optional(fields.lastSequence, uint32),
    diagnosticCode: optional(fields.diagnosticCode, text),
  };
}

function record(value: unknown): Record<string, unknown> {
  if (!isRecord(value)) throw new Error('Registry recovery record is invalid');
  return value;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function array(value: unknown): unknown[] {
  if (!Array.isArray(value)) throw new Error('Registry recovery list is invalid');
  return value;
}

function text(value: unknown): string {
  if (typeof value !== 'string') throw new Error('Registry recovery text is invalid');
  return value;
}

function boolean(value: unknown): boolean {
  if (typeof value !== 'boolean') throw new Error('Registry recovery boolean is invalid');
  return value;
}

function uint64(value: unknown): bigint {
  if (typeof value !== 'bigint' || value < 0n || value > 18_446_744_073_709_551_615n) {
    throw new Error('Registry recovery integer is outside uint64');
  }
  return value;
}

function uint32(value: unknown): number {
  const integer = uint64(value);
  if (integer > 4_294_967_295n) throw new Error('Registry recovery integer is outside uint32');
  return Number(integer);
}

function enumeration<Value extends string>(value: unknown, values: readonly Value[]): Value {
  const result = values.find((candidate) => candidate === value);
  if (result === undefined) throw new Error('Registry recovery enum is invalid');
  return result;
}

function optional<Value>(value: unknown, decode: (value: unknown) => Value): Value | undefined {
  return value === undefined || value === null ? undefined : decode(value);
}
