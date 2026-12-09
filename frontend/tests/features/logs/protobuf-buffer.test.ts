import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { LogLevel, LogRecordSchema, LogSnapshotSchema } from '@/gen/proto/meow/application/logs/v1/logs_pb';
import { applicationLogJson, applicationLogRecord, applicationLogSnapshot } from '@/lib/api/application-log-codec';
import { emptyLogBuffer, mergeLogSnapshot } from '@/features/logs/log-buffer';

describe('Protobuf application log model', () => {
  it('retains exact adjacent uint64 sequences and deduplicates actual message identities', () => {
    const first = create(LogRecordSchema, {
      sessionId: 'session',
      level: LogLevel.INFO,
      sequence: 9_007_199_254_740_992n,
      message: 'first',
    });
    const second = create(LogRecordSchema, { ...first, sequence: first.sequence + 1n, message: 'second' });
    const snapshot = applicationLogSnapshot(
      create(LogSnapshotSchema, {
        sessionId: 'session',
        writer: {},
        pages: [{ level: LogLevel.INFO, records: [second, first], forwardCursor: 'next', backwardCursor: 'previous' }],
      }),
    );
    const buffer = mergeLogSnapshot(emptyLogBuffer(), snapshot);
    expect(buffer.rows.info.map((record) => record.sequence)).toEqual([first.sequence, second.sequence]);
    expect(mergeLogSnapshot(buffer, snapshot).rows.info).toHaveLength(2);
    expect(buffer.forward).toEqual(['next']);
  });

  it('exports canonical uint64 strings without Protobuf implementation fields', () => {
    const record = applicationLogRecord(
      create(LogRecordSchema, {
        sessionId: 'session',
        level: LogLevel.ERROR,
        sequence: 18_446_744_073_709_551_615n,
        message: '日志',
        fields: { source: 'source-1' },
      }),
    );
    const json = JSON.parse(applicationLogJson(record));
    expect(json.sequence).toBe('18446744073709551615');
    expect(json.message).toBe('日志');
    expect(json.fields).toEqual({ source: 'source-1' });
    expect(json.$typeName).toBeUndefined();
  });

  it('bounds retained messages without serializing BigInt records as JSON', () => {
    const records = Array.from({ length: 1200 }, (_, index) =>
      create(LogRecordSchema, {
        sessionId: 'session',
        level: LogLevel.INFO,
        sequence: BigInt(index + 1),
        message: '日志'.repeat(1000),
      }),
    );
    const snapshot = applicationLogSnapshot(
      create(LogSnapshotSchema, {
        sessionId: 'session',
        writer: {},
        pages: [{ level: LogLevel.INFO, records }],
      }),
    );
    const buffer = mergeLogSnapshot(emptyLogBuffer(), snapshot);
    expect(buffer.rows.info.length).toBeLessThan(1000);
    expect(buffer.rows.info[buffer.rows.info.length - 1]?.sequence).toBe(1200n);
    expect(buffer.rows.info.every((record) => record.message === records[0].message)).toBe(true);
  });

  it('rejects missing writer state and unspecified log levels', () => {
    expect(() => applicationLogSnapshot(create(LogSnapshotSchema))).toThrow('writer');
    expect(() => applicationLogRecord(create(LogRecordSchema))).toThrow('level');
  });
});
