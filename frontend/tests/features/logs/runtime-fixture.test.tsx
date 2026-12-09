import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { describe, expect, it } from 'vitest';
import { ReadLogsResponseSchema } from '@/gen/proto/meow/application/logs/v1/logs_pb';
import { decodeProto, protobufValue } from '@/lib/api/protobuf';
import { applicationLogSnapshot } from '@/lib/api/application-log-codec';
import { emptyLogBuffer, mergeLogSnapshot } from '@/features/logs/log-buffer';
import type { ApplicationLogSnapshot } from '@/types/applicationLog';

const fixturePath = process.env.FORENSICS_LOG_PROTO_FIXTURE;
const suite = fixturePath ? describe : describe.skip;

suite('actual Rust application log response', () => {
  function snapshot(): ApplicationLogSnapshot {
    return applicationLogSnapshot(
      protobufValue(decodeProto(ReadLogsResponseSchema, new Uint8Array(readFileSync(fixturePath!))).result),
    );
  }

  it('keeps all three real levels and deduplicates repeated responses', () => {
    const input = snapshot();
    const first = mergeLogSnapshot(emptyLogBuffer(), input);
    const second = mergeLogSnapshot(first, input);
    expect(second.rows.info).toEqual(first.rows.info);
    expect(second.rows.warning[0].message).toBe('warning');
    expect(second.rows.error[0].message).toBe('error');
    expect(second.forward).toHaveLength(3);
  });

  it('keeps query boundaries when the real service returns empty filtered pages', () => {
    const input = applicationLogSnapshot(
      protobufValue(
        decodeProto(ReadLogsResponseSchema, new Uint8Array(readFileSync(join(dirname(fixturePath!), 'empty.pb'))))
          .result,
      ),
    );
    const buffer = mergeLogSnapshot(emptyLogBuffer(), input);
    expect(Object.values(buffer.rows).flat()).toHaveLength(0);
    expect(buffer.forward).toEqual(input.pages.map((page) => page.forwardCursor));
    expect(buffer.backward).toEqual(input.pages.map((page) => page.backwardCursor));
    const populated = mergeLogSnapshot(emptyLogBuffer(), snapshot());
    expect(mergeLogSnapshot(populated, input).rows).toBe(populated.rows);
  });
});
