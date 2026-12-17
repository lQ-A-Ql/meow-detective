import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { EventFrameSchema } from '@/gen/proto/meow/events/v1/events_pb';
import {
  ImportPhase,
  ImportPhaseState,
  PartialResultKind,
  ResultFreshness,
} from '@/gen/proto/meow/events/imports/v1/import_pb';
import { AnalysisExtractionPhase, FileExtractionPhase } from '@/gen/proto/meow/events/analysis/v1/analysis_pb';
import { applicationEvent } from '@/lib/events/event-codec';
import type { AnalysisExtractionProgress } from '@/types/analysis';
import type { FileExtractionProgress } from '@/types/files';
import type { ImportPhaseProgress } from '@/types/import';
import type { StructureRunSignal } from '@/types/structureRunSignal';

const maximum = (1n << 64n) - 1n;

describe('Protobuf application events', () => {
  it('keeps exact import metrics and partial counts through binary decoding', () => {
    const frame = create(EventFrameSchema, {
      eventId: 'event-import',
      timestamp: '2026-12-07T04:00:00+08:00',
      payload: {
        case: 'importPhaseProgress',
        value: {
          caseId: 'case',
          jobId: 'job',
          phase: ImportPhase.ENUMERATE,
          state: ImportPhaseState.RUNNING,
          metrics: { rowsProcessed: maximum - 1n, rowsTotal: maximum, bytesProcessed: maximum },
          partialResults: [
            {
              kind: PartialResultKind.FILE_ROWS,
              scopeId: 'source',
              readyCount: maximum,
              freshness: ResultFreshness.PARTIAL,
            },
          ],
        },
      },
    });
    const decoded = applicationEvent(fromBinary(EventFrameSchema, toBinary(EventFrameSchema, frame)));
    const progress = decoded.payload as ImportPhaseProgress;
    expect(decoded.topic).toBe('import-phase-progress');
    expect(progress.phase).toBe('enumerate');
    expect(progress.state).toBe('running');
    expect(progress.metrics.rowsTotal! - progress.metrics.rowsProcessed).toBe(1n);
    expect(progress.metrics.bytesProcessed).toBe(maximum);
    expect(progress.partialResults[0].readyCount).toBe(maximum);
    expect(progress.partialResults[0].kind).toBe('fileRows');
  });

  it('preserves analysis and extraction counters without numeric conversion', () => {
    const analysis = applicationEvent(
      create(EventFrameSchema, {
        payload: {
          case: 'analysisExtractionProgress',
          value: { phase: AnalysisExtractionPhase.COMPLETED, artifactCount: maximum },
        },
      }),
    ).payload as AnalysisExtractionProgress;
    expect(analysis.phase).toBe('completed');
    expect(analysis.artifactCount).toBe(maximum);
    const extraction = applicationEvent(
      create(EventFrameSchema, {
        payload: {
          case: 'fileExtractProgress',
          value: {
            phase: FileExtractionPhase.COMPLETED_WITH_WARNING,
            bytesWritten: maximum,
            totalBytes: maximum,
          },
        },
      }),
    ).payload as FileExtractionProgress;
    expect(extraction.phase).toBe('completedWithWarning');
    expect(extraction.totalBytes).toBe(maximum);
  });

  it('keeps the persisted run sequence and mutually exclusive activity scope', () => {
    const event = applicationEvent(
      create(EventFrameSchema, {
        payload: {
          case: 'structureRunChanged',
          value: {
            caseId: 'case',
            runId: 'run',
            attemptId: 'attempt',
            attemptNumber: 2,
            sequence: maximum,
            scope: { case: 'activity', value: { workKey: 'work', subjectId: 'source' } },
          },
        },
      }),
    );
    const signal = event.payload as StructureRunSignal;
    expect(event.topic).toBe('structure-run-changed');
    expect(signal.sequence).toBe(maximum);
    expect(signal.scope).toMatchObject({ kind: 'activity', workKey: 'work', subjectId: 'source' });
  });

  it('does not interpret the retired field 12 as an event payload', () => {
    const frame = fromBinary(EventFrameSchema, Uint8Array.of(0x62, 0x00));
    expect(frame.payload.case).toBeUndefined();
    expect(() => applicationEvent(frame)).toThrow();
  });

  it('rejects absent event payloads, required metrics and unknown enum values', () => {
    for (const frame of [
      create(EventFrameSchema),
      create(EventFrameSchema, {
        payload: { case: 'importPhaseProgress', value: { phase: ImportPhase.ENUMERATE } },
      }),
      create(EventFrameSchema, {
        payload: {
          case: 'analysisExtractionProgress',
          value: { phase: 2147483647 as AnalysisExtractionPhase },
        },
      }),
      create(EventFrameSchema, {
        payload: { case: 'structureRunChanged', value: { sequence: 1n } },
      }),
    ]) {
      expect(() => applicationEvent(frame)).toThrow();
    }
  });
});

const fixture = process.env.FORENSICS_EVENT_PROTO_FIXTURE;
(fixture ? describe : describe.skip)('actual Rust Raw Channel body', () => {
  it('decodes the exact sequence emitted by the Rust channel endpoint', () => {
    const decoded = fromBinary(EventFrameSchema, new Uint8Array(readFileSync(fixture!)));
    const event = applicationEvent(decoded);
    expect(event.eventId).toBe('event-1');
    const signal = event.payload as StructureRunSignal;
    expect(signal.sequence).toBe(maximum);
    expect(signal.scope).toEqual({ kind: 'run' });
  });
});
