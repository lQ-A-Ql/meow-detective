import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { EventPageSchema } from '@/gen/proto/meow/structure/events/v1/events_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { JobSnapshotSchema, JobStatus } from '@/gen/proto/meow/jobs/v1/jobs_pb';
import { eventPage } from '@/lib/api/structure-page-codec';
import { jobSnapshot } from '@/lib/api/jobs-codec';

describe('StructureRuns and Jobs Protobuf', () => {
  it('preserves bigint event identities through real generated encoders', () => {
    const input = create(EventPageSchema, {
      snapshot: {
        caseId: 'case',
        runId: 'run',
        attemptId: 'attempt',
        queryVersion: 'query',
        eventSequence: 18446744073709551615n,
      },
      entries: [
        {
          runId: 'run',
          attemptId: 'attempt',
          sequence: 9007199254740993n,
          event: { case: 'stateChanged', value: RunState.SUCCEEDED },
        },
      ],
    });
    const page = eventPage(fromBinary(EventPageSchema, toBinary(EventPageSchema, input)));
    expect(page.eventSequence).toBe(18446744073709551615n);
    expect(page.entries[0].sequence).toBe(9007199254740993n);
  });

  it('uses the shared case-scoped run reference and retains explicit zero', () => {
    const input = create(JobSnapshotSchema, {
      id: 'job',
      status: JobStatus.PENDING,
      completedPartitions: 0,
      structureRun: { caseId: 'case', runId: 'run', attemptId: 'attempt', state: RunState.QUEUED },
    });
    const result = jobSnapshot(fromBinary(JobSnapshotSchema, toBinary(JobSnapshotSchema, input)));
    expect(result.completedPartitions).toBe(0);
    expect(result.structureRun?.caseId).toBe('case');
    expect(result.structureRun?.state).toBe('queued');
  });
});
