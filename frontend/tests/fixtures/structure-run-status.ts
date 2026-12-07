import type { StructureRunSummary } from '@/types/structureRun';
import { create } from '@bufbuild/protobuf';
import { RunSummarySchema } from '@/gen/proto/meow/structure/query/v1/query_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { summary } from '@/lib/api/structure-codec';

export const structureRunStatus: StructureRunSummary = summary(
  create(RunSummarySchema, {
    reference: { caseId: 'case', runId: 'source-run', attemptId: 'source-attempt', state: RunState.FAILED },
    attemptNumber: 2,
    eventSequence: 17n,
    queryVersion: 'source-result-v2',
    targetCount: 3n,
    activityCount: 8n,
  }),
);
