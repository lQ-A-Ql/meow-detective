import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  CreateCaseRequestSchema,
  CreateCaseResponseSchema,
  DeleteCaseResponseSchema,
  GetCurrentCaseResponseSchema,
  GetRecentCasesResponseSchema,
} from '@/gen/proto/meow/cases/v1/lifecycle_pb';
import { ErrorCategory } from '@/gen/proto/meow/common/v1/error_pb';
import { protobufValue } from '@/lib/api/protobuf';

describe('case lifecycle binary protocol', () => {
  it('preserves absent and explicitly empty examiner values', () => {
    for (const examiner of [undefined, '', '调查员']) {
      const input = create(CreateCaseRequestSchema, { caseRoot: 'C:\\cases', name: '案件', examiner });
      const decoded = fromBinary(CreateCaseRequestSchema, toBinary(CreateCaseRequestSchema, input));
      expect(decoded.examiner).toBe(examiner);
      expect(decoded.name).toBe('案件');
    }
  });

  it('preserves complete case metadata and an empty current session', () => {
    const input = create(CreateCaseResponseSchema, {
      result: {
        case: 'value',
        value: {
          id: 'case',
          name: '案件',
          number: '',
          createdAt: '2026-12-07T12:00:00+00:00',
          updatedAt: '2026-12-07T12:01:00+00:00',
        },
      },
    });
    const decoded = fromBinary(CreateCaseResponseSchema, toBinary(CreateCaseResponseSchema, input));
    const value = protobufValue(decoded.result);
    expect(value.number).toBe('');
    expect(value.examiner).toBeUndefined();
    expect(value.updatedAt).toBe('2026-12-07T12:01:00+00:00');
    const empty = create(GetCurrentCaseResponseSchema, { result: { case: 'value', value: {} } });
    const current = fromBinary(GetCurrentCaseResponseSchema, toBinary(GetCurrentCaseResponseSchema, empty));
    expect(protobufValue(current.result).current).toBeUndefined();
  });

  it('keeps recent cases ordered and projects typed errors', () => {
    const input = create(GetRecentCasesResponseSchema, {
      result: {
        case: 'value',
        value: {
          items: [
            { caseRoot: 'C:\\new', name: '新案件', openedAt: '2026-12-07T12:00:00Z' },
            { caseRoot: 'C:\\old', name: '旧案件', openedAt: '2026-12-06T12:00:00Z' },
          ],
        },
      },
    });
    const decoded = fromBinary(GetRecentCasesResponseSchema, toBinary(GetRecentCasesResponseSchema, input));
    expect(protobufValue(decoded.result).items.map((item) => item.caseRoot)).toEqual(['C:\\new', 'C:\\old']);
    const failure = create(DeleteCaseResponseSchema, {
      result: {
        case: 'error',
        value: { category: ErrorCategory.TIMEOUT, code: 'TIMEOUT', message: 'active reads', retryable: true },
      },
    });
    const response = fromBinary(DeleteCaseResponseSchema, toBinary(DeleteCaseResponseSchema, failure));
    expect(() => protobufValue(response.result)).toThrow(
      expect.objectContaining({ code: 'TIMEOUT', category: 'timeout' }),
    );
  });
});
