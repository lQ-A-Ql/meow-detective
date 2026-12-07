import { fromJson } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { JobSnapshotSchema } from '@/gen/proto/meow/jobs/v1/jobs_pb';
import { CallHostToolResponseSchema, HostMetricsSchema } from '@/gen/proto/meow/mcp/v1/management_pb';
import { attributeInput } from '@/lib/api/attributes-codec';
import { jobSnapshot } from '@/lib/api/jobs-codec';
import { mcpToolResult } from '@/lib/api/mcp-codec';
import { mcpJsonValue } from '@/lib/api/mcp-json-codec';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';

function dynamicResult(value: unknown): unknown {
  const response = decodeProto(
    CallHostToolResponseSchema,
    encodeProto(CallHostToolResponseSchema, {
      result: {
        case: 'value',
        value: { outcome: { case: 'value', value: attributeInput(value) } },
      },
    }),
  );
  const result = mcpToolResult(protobufValue(response.result));
  if (!result.success) throw new Error(result.error);
  return result.data;
}

describe('MCP job ProtoJSON adaptation', () => {
  it('decodes job progress, partition counts, and the nested run through the binary response', () => {
    const value = dynamicResult([
      {
        id: 'job-1',
        name: 'Import disk01',
        scope: 'import',
        progress: 42,
        status: 'JOB_STATUS_RUNNING',
        detail: 'Extracting filesystem',
        warningCount: 2,
        skippedCount: 1,
        failedCount: 0,
        partial: true,
        currentPartition: 'partition-1',
        completedPartitions: 0,
        totalPartitions: 8,
        partitionProgress: 42,
        structureRun: {
          caseId: 'case-1',
          runId: 'run-1',
          attemptId: 'attempt-1',
          state: 'RUN_STATE_PARTIAL',
        },
      },
    ]);
    if (!Array.isArray(value)) throw new TypeError('Expected an MCP job array');
    expect(value[0].progress).toBe(42n);
    const jobs = value.map((item: unknown) => jobSnapshot(fromJson(JobSnapshotSchema, mcpJsonValue(item))));
    expect(jobs[0]).toMatchObject({
      id: 'job-1',
      progress: 42,
      status: 'running',
      warningCount: 2,
      skippedCount: 1,
      failedCount: 0,
      partial: true,
      completedPartitions: 0,
      totalPartitions: 8,
      partitionProgress: 42,
      structureRun: {
        caseId: 'case-1',
        runId: 'run-1',
        attemptId: 'attempt-1',
        state: 'partial',
      },
    });
    expect(value[0].progress).toBe(42n);
    expect(value[0].completedPartitions).toBe(0n);
  });

  it('preserves absent optional fields through the binary response', () => {
    const value = dynamicResult({ id: 'job-1', status: 'JOB_STATUS_PENDING' });
    const job = jobSnapshot(fromJson(JobSnapshotSchema, mcpJsonValue(value)));
    expect(job.progress).toBe(0);
    expect(job.currentPartition).toBeUndefined();
    expect(job.completedPartitions).toBeUndefined();
    expect(job.totalPartitions).toBeUndefined();
    expect(job.partitionProgress).toBeUndefined();
    expect(job.structureRun).toBeUndefined();
  });

  it('preserves full uint64 values when decoding the actual metrics schema', () => {
    const maximum = 18_446_744_073_709_551_615n;
    const value = dynamicResult({ totalCalls: maximum, totalDurationMs: 9_007_199_254_740_993n });
    const metrics = fromJson(HostMetricsSchema, mcpJsonValue(value));
    expect(metrics.totalCalls).toBe(maximum);
    expect(metrics.totalDurationMs).toBe(9_007_199_254_740_993n);
    expect(value).toEqual({ totalCalls: maximum, totalDurationMs: 9_007_199_254_740_993n });
  });

  it('lets the job schema reject integers outside uint32 without truncating them', () => {
    for (const progress of [4_294_967_296n, 18_446_744_073_709_551_615n]) {
      const value = dynamicResult({ id: 'job-1', status: 'JOB_STATUS_RUNNING', progress });
      expect(() => fromJson(JobSnapshotSchema, mcpJsonValue(value))).toThrow();
      expect(value).toEqual({ id: 'job-1', status: 'JOB_STATUS_RUNNING', progress });
    }
  });

  it('creates new JSON containers without modifying frozen input values', () => {
    const nested = Object.freeze({ count: 42n, text: 'evidence', enabled: false });
    const values = Object.freeze([nested, null, 1.25]);
    const input = Object.freeze({ values });
    const converted = mcpJsonValue(input);
    expect(converted).toEqual({
      values: [{ count: '42', text: 'evidence', enabled: false }, null, 1.25],
    });
    expect(converted).not.toBe(input);
    expect(input.values).toBe(values);
    expect(input.values[0]).toBe(nested);
    expect(nested.count).toBe(42n);
  });
});
