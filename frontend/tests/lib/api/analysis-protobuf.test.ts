import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { ParseStatus, EvidenceTimeSchema } from '@/gen/proto/meow/analysis/v1/common_pb';
import {
  AndroidPackageSummarySchema,
  SystemInfoSchema,
  EvidenceClassificationSummarySchema,
} from '@/gen/proto/meow/analysis/v1/system_pb';
import { PluginFamilyEntriesSchema } from '@/gen/proto/meow/analysis/v1/plugin_pb';
import { GetFileClassificationBoardRequestSchema } from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import { analysisProjection } from '@/lib/api/analysis-projection';
import { ReceiptKind, ReceiptRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { ResultPublicationState } from '@/gen/proto/meow/common/v1/result_pb';

describe('analysis Protobuf projections', () => {
  it('preserves the exact published receipt and record origin', () => {
    const result = create(ReceiptRefSchema, {
      id: 'published-receipt',
      kind: ReceiptKind.SNAPSHOT_ANALYSIS,
      generation: {
        generation: 'catalog',
        sourceRevision: { caseId: 'case', sourceId: 'source', revision: 9_007_199_254_740_993n },
      },
    });
    const value = create(PluginFamilyEntriesSchema, {
      result,
      entries: [
        {
          artifactId: 'record',
          attrs: { fields: {} },
          createdAt: { text: '2026-12-11T00:00:00Z' },
          identity: {
            evidenceRef: {
              target: { case: 'artifact', value: { artifactId: 'record', generation: result.generation } },
            },
            origin: {
              storageGeneration: 'original',
              recordRevision: 9_007_199_254_740_993n,
              publication: ResultPublicationState.CONFIRMED,
            },
          },
        },
      ],
    });
    const projected = analysisProjection(
      PluginFamilyEntriesSchema,
      fromBinary(PluginFamilyEntriesSchema, toBinary(PluginFamilyEntriesSchema, value)),
    );
    expect(projected.result).toEqual(result);
    expect(projected.entries[0].identity?.origin?.recordRevision).toBe(9_007_199_254_740_993n);
    expect(projected.entries[0].identity?.origin?.publication).toBe('confirmed');
    expect(projected.entries[0].identity?.evidenceRef.target.case).toBe('artifact');
  });
  it('carries the case identity in classification requests', () => {
    const message = create(GetFileClassificationBoardRequestSchema, {
      caseId: 'case-1',
      dataSourceId: 'ds-windows',
      sampleSize: 250,
    });
    const decoded = fromBinary(
      GetFileClassificationBoardRequestSchema,
      toBinary(GetFileClassificationBoardRequestSchema, message),
    );
    expect(decoded.caseId).toBe('case-1');
    expect(decoded.dataSourceId).toBe('ds-windows');
    expect(decoded.sampleSize).toBe(250);
  });

  it('retains counts beyond the numeric precision limit', () => {
    const count = 9_007_199_254_740_993n;
    const message = create(AndroidPackageSummarySchema, {
      status: ParseStatus.PARSED,
      totalCount: count,
      pageTotal: count,
    });
    const decoded = fromBinary(AndroidPackageSummarySchema, toBinary(AndroidPackageSummarySchema, message));
    const projected = analysisProjection(AndroidPackageSummarySchema, decoded);
    expect(projected.totalCount).toBe(count);
    expect(projected.pageTotal).toBe(count);
    expect(projected.status).toBe('parsed');
  });

  it('preserves source time text independently of an optional normalized timestamp', () => {
    const message = create(SystemInfoSchema, {
      status: ParseStatus.PARTIAL,
      installDate: create(EvidenceTimeSchema, { text: '2026-12-07', unixMillis: undefined }),
      shutdownTime: create(EvidenceTimeSchema, {
        text: '2026-12-07T10:00:00Z',
        unixMillis: BigInt(Date.parse('2026-12-07T10:00:00Z')),
      }),
    });
    const projected = analysisProjection(SystemInfoSchema, message);
    expect(projected.installDate).toBe('2026-12-07');
    expect(projected.shutdownTime).toBe('2026-12-07T10:00:00Z');
    expect(projected.computerName).toBeUndefined();
  });

  it('uses shared typed attributes without converting their integers to numbers', () => {
    const value = create(PluginFamilyEntriesSchema, {
      entries: [
        {
          artifactId: 'artifact',
          fileId: 'file',
          createdAt: {
            text: '2026-12-07T10:00:00Z',
            unixMillis: BigInt(Date.parse('2026-12-07T10:00:00Z')),
          },
          attrs: {
            fields: { offset: { value: { case: 'unsignedInteger', value: 9_007_199_254_740_993n } } },
          },
        },
      ],
    });
    const projected = analysisProjection(PluginFamilyEntriesSchema, value);
    expect(projected.entries[0].attrs.offset).toBe(9_007_199_254_740_993n);
  });

  it('rejects unspecified parse status', () => {
    expect(() => analysisProjection(SystemInfoSchema, create(SystemInfoSchema))).toThrow();
  });

  it('requires summary totals supplied by the producer', () => {
    const value = create(EvidenceClassificationSummarySchema, {
      status: ParseStatus.PARSED,
      generatedAt: { text: '2026-12-07T10:00:00Z' },
    });
    expect(() => analysisProjection(EvidenceClassificationSummarySchema, value)).toThrow('.totals is required');
  });
});
