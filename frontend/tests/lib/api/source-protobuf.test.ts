import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { BinaryWriter, WireType } from '@bufbuild/protobuf/wire';
import { describe, expect, it } from 'vitest';
import { DataSourceSummarySchema } from '@/gen/proto/meow/sources/v1/sources_pb';
import { sourceSummary } from '@/lib/api/source-codec';
import { RunReferenceSchema } from '@/gen/proto/meow/structure/v1/run_pb';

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
    const run = create(RunReferenceSchema, { caseId: 'case', runId: 'run', attemptId: 'attempt' });
    const binary = new BinaryWriter()
      .raw(toBinary(RunReferenceSchema, run))
      .tag(4, WireType.Varint)
      .int32(1234)
      .finish();
    const decoded = fromBinary(RunReferenceSchema, binary);
    expect(decoded.state).toBe(1234);
    expect(() =>
      sourceSummary(
        create(DataSourceSummarySchema, {
          platform: 'windows',
          structureRun: decoded,
        }),
      ),
    ).toThrow('Unknown structure run state');
  });
});
