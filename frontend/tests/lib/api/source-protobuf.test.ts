import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { DataSourceSummarySchema } from '@/gen/proto/meow/sources/v1/sources_pb';
import { sourceSummary } from '@/lib/api/source-codec';

describe('source query Protobuf', () => {
  it('preserves exact source versions, parent versions, and byte ranges', () => {
    const maximum = (1n << 64n) - 1n;
    const message = create(DataSourceSummarySchema, {
      id: 'source',
      platform: 'windows',
      fileCount: maximum,
      evidenceSize: maximum,
      capture: { source: { caseId: 'case', sourceId: 'source', revision: maximum }, acquisitionId: 'acquisition' },
      catalogGeneration: 'generation',
      partitions: [{ index: 1, offset: 9_007_199_254_740_993n, length: maximum }],
      derivation: { parents: [{ dataSourceId: 'parent', revision: maximum - 1n }] },
    });
    const decoded = fromBinary(DataSourceSummarySchema, toBinary(DataSourceSummarySchema, message));
    const source = sourceSummary(decoded);
    expect(source.capture?.source?.revision).toBe(maximum);
    expect(source.catalogGeneration).toBe('generation');
    expect(source.partitions[0].offset).toBe(9_007_199_254_740_993n);
    expect(source.derivation?.parents[0].revision).toBe(maximum - 1n);
    expect(source.fileCount).toBe(maximum);
  });

  it('rejects unsupported platforms and unknown run states', () => {
    expect(() => sourceSummary(create(DataSourceSummarySchema, { platform: 'unsupported' }))).toThrow();
    expect(() =>
      sourceSummary(
        create(DataSourceSummarySchema, {
          platform: 'windows',
          structureRun: { runId: 'run', attemptId: 'attempt', state: 'unknown' },
        }),
      ),
    ).toThrow();
  });
});
