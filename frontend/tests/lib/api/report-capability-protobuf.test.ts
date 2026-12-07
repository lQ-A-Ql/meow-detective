import { describe, expect, it } from 'vitest';
import { create } from '@bufbuild/protobuf';
import { encodeProto, decodeProto, protobufValue } from '@/lib/api/protobuf';
import {
  ExportReportRequestSchema,
  ExportReportResponseSchema,
  ReportScopeSchema,
  ReportFormat,
  ReportStatus,
} from '@/gen/proto/meow/report/v1/report_pb';
import {
  CapabilityKind,
  CapabilityState,
  CapabilityMatrixResponseSchema,
  GetSourceCapabilitiesRequestSchema,
  SourceCapabilityRequestSchema,
} from '@/gen/proto/meow/capability/v1/capability_pb';
import { ReceiptKind } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { ErrorCategory } from '@/gen/proto/meow/common/v1/error_pb';

const receipt = {
  kind: ReceiptKind.SNAPSHOT_ANALYSIS,
  generation: {
    sourceRevision: { caseId: 'case', sourceId: 'source', revision: 18_446_744_073_709_551_615n },
    generation: 'catalog',
  },
  id: 'confirmed-receipt',
};

describe('report and capability binary messages', () => {
  it('preserves the selected receipt and every uint64 bit', () => {
    const bytes = encodeProto(ExportReportResponseSchema, {
      result: {
        case: 'value',
        value: {
          id: 'report',
          status: ReportStatus.COMPLETED,
          fileSize: 9_007_199_254_740_993n,
          request: {
            caseId: 'case',
            format: ReportFormat.JSON,
            scope: create(ReportScopeSchema, { operatingSystem: true }),
            analysisReceipts: [receipt],
          },
        },
      },
    });
    const decoded = protobufValue(decodeProto(ExportReportResponseSchema, bytes).result);
    expect(decoded.fileSize).toBe(9_007_199_254_740_993n);
    expect(decoded.request?.analysisReceipts[0].generation?.sourceRevision?.revision).toBe(18_446_744_073_709_551_615n);
    const request = decodeProto(ExportReportRequestSchema, encodeProto(ExportReportRequestSchema, decoded.request!));
    expect(decoded.status).toBe(ReportStatus.COMPLETED);
    expect(request.format).toBe(ReportFormat.JSON);
    expect(request.analysisReceipts[0].id).toBe('confirmed-receipt');
  });

  it('keeps generated capability enums and bigint progress values', () => {
    const bytes = encodeProto(CapabilityMatrixResponseSchema, {
      result: {
        case: 'value',
        value: {
          sources: [
            {
              dataSourceId: 'source',
              capability: CapabilityKind.ARTIFACTS,
              state: CapabilityState.READY,
              revision: 9_223_372_036_854_775_807n,
              progress: { done: 9_007_199_254_740_993n, total: 18_446_744_073_709_551_615n },
              resultReceipt: receipt,
            },
          ],
        },
      },
    });
    const row = protobufValue(decodeProto(CapabilityMatrixResponseSchema, bytes).result).sources[0];
    expect(row.capability).toBe(CapabilityKind.ARTIFACTS);
    expect(row.state).toBe(CapabilityState.READY);
    expect(row.revision).toBe(9_223_372_036_854_775_807n);
    expect(row.progress?.done).toBe(9_007_199_254_740_993n);
  });

  it('propagates protocol errors without issuing a replacement request', () => {
    const bytes = encodeProto(ExportReportResponseSchema, {
      result: {
        case: 'error',
        value: { category: ErrorCategory.VALIDATION, code: 'REPORT_INPUT_UNAVAILABLE', message: 'Unavailable' },
      },
    });
    expect(() => protobufValue(decodeProto(ExportReportResponseSchema, bytes).result)).toThrow(
      expect.objectContaining({ code: 'REPORT_INPUT_UNAVAILABLE' }),
    );
  });

  it('retains the originating case in capability queries and controls', () => {
    const query = decodeProto(
      GetSourceCapabilitiesRequestSchema,
      encodeProto(GetSourceCapabilitiesRequestSchema, { caseId: 'original-case' }),
    );
    expect(query.caseId).toBe('original-case');
    const control = decodeProto(
      SourceCapabilityRequestSchema,
      encodeProto(SourceCapabilityRequestSchema, {
        caseId: query.caseId,
        dataSourceId: 'source',
        capability: CapabilityKind.ARTIFACTS,
      }),
    );
    expect(control.caseId).toBe('original-case');
    expect(control.dataSourceId).toBe('source');
    expect(control.capability).toBe(CapabilityKind.ARTIFACTS);
  });
});
