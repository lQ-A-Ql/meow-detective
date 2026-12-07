import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  EntryStatus,
  CreateEntryRequestSchema,
  EntryListResponseSchema,
  EntryRequestSchema,
  ListEntriesRequestSchema,
  UpdateEntryRequestSchema,
} from '@/gen/proto/meow/notebook/v1/notebook_pb';
import { ListStepsRequestSchema, StepListResponseSchema } from '@/gen/proto/meow/notebook/steps/v1/steps_pb';
import { AddCitationRequestSchema } from '@/gen/proto/meow/notebook/citations/v1/citations_pb';
import { fileReferenceMessage } from '../../support/file-reference-message';
import {
  ProofRequestSchema,
  ProofResponseSchema,
  SealResponseSchema,
  SnapshotRequestSchema,
} from '@/gen/proto/meow/ledger/v1/ledger_pb';
import { protobufValue } from '@/lib/api/protobuf';

describe('Notebook Protobuf field presence', () => {
  it('retains thread page size and continuation in the owning case', () => {
    const request = create(EntryRequestSchema, {
      caseId: 'case',
      entryId: 'thread',
      limit: 1,
      cursor: 'thread-cursor',
    });
    const decoded = fromBinary(EntryRequestSchema, toBinary(EntryRequestSchema, request));
    expect(decoded.caseId).toBe('case');
    expect(decoded.entryId).toBe('thread');
    expect(decoded.limit).toBe(1);
    expect(decoded.cursor).toBe('thread-cursor');
  });
  it('preserves the owning case, continuation, and complete citation target', () => {
    const request = create(CreateEntryRequestSchema, { caseId: 'case-a' });
    expect(fromBinary(CreateEntryRequestSchema, toBinary(CreateEntryRequestSchema, request)).caseId).toBe('case-a');
    const page = create(EntryListResponseSchema, {
      result: { case: 'value', value: { entries: [], nextCursor: 'cursor' } },
    });
    expect(
      protobufValue(fromBinary(EntryListResponseSchema, toBinary(EntryListResponseSchema, page)).result).nextCursor,
    ).toBe('cursor');
    const citation = create(AddCitationRequestSchema, {
      caseId: 'case-a',
      entryId: 'note',
      target: {
        value: { case: 'evidence', value: fileReferenceMessage('42', 'case-a', 'source-b', 9_007_199_254_740_993n) },
      },
    });
    const decoded = fromBinary(AddCitationRequestSchema, toBinary(AddCitationRequestSchema, citation));
    const target = decoded.target?.value;
    expect(target?.case).toBe('evidence');
    if (target?.case === 'evidence' && target.value.target.case === 'file') {
      expect(target.value.target.value.generation?.sourceRevision?.sourceId).toBe('source-b');
      expect(target.value.target.value.generation?.sourceRevision?.revision).toBe(9_007_199_254_740_993n);
    } else {
      throw new Error('File evidence target is required');
    }
  });
  it('distinguishes absent updates from clearing text and tags', () => {
    const omitted = fromBinary(
      UpdateEntryRequestSchema,
      toBinary(UpdateEntryRequestSchema, create(UpdateEntryRequestSchema, { entryId: 'entry' })),
    );
    expect(omitted.bodyMarkdown).toBeUndefined();
    expect(omitted.tags).toBeUndefined();
    expect(omitted.status).toBeUndefined();
    const explicit = fromBinary(
      UpdateEntryRequestSchema,
      toBinary(
        UpdateEntryRequestSchema,
        create(UpdateEntryRequestSchema, {
          entryId: 'entry',
          bodyMarkdown: '',
          tags: { values: [] },
          status: EntryStatus.DRAFT,
        }),
      ),
    );
    expect(explicit.bodyMarkdown).toBe('');
    expect(explicit.tags?.values).toEqual([]);
    expect(explicit.status).toBe(EntryStatus.DRAFT);
  });

  it('preserves omitted filters and an explicit false result filter', () => {
    const absent = fromBinary(
      ListEntriesRequestSchema,
      toBinary(ListEntriesRequestSchema, create(ListEntriesRequestSchema)),
    );
    expect(absent.entryType).toBeUndefined();
    expect(absent.status).toBeUndefined();
    const failure = fromBinary(
      ListStepsRequestSchema,
      toBinary(ListStepsRequestSchema, create(ListStepsRequestSchema, { success: false })),
    );
    expect(failure.success).toBe(false);
  });

  it('keeps unknown step state and full integer duration', () => {
    const response = create(StepListResponseSchema, {
      result: {
        case: 'value',
        value: {
          steps: [{ id: 'pending' }, { id: 'complete', durationMs: 9_007_199_254_740_993n, success: false }],
        },
      },
    });
    const decoded = fromBinary(StepListResponseSchema, toBinary(StepListResponseSchema, response));
    const steps = protobufValue(decoded.result).steps;
    expect(steps[0].durationMs).toBeUndefined();
    expect(steps[0].success).toBeUndefined();
    expect(steps[1].durationMs).toBe(9_007_199_254_740_993n);
    expect(steps[1].success).toBe(false);
  });
});

describe('Ledger Protobuf integers and results', () => {
  it('preserves complete sequences and explicit pagination cursors', () => {
    const maximum = (1n << 64n) - 1n;
    const request = fromBinary(
      ProofRequestSchema,
      toBinary(ProofRequestSchema, create(ProofRequestSchema, { caseId: 'case', batchId: 'batch', sequence: maximum })),
    );
    expect(request.sequence).toBe(maximum);
    const page = fromBinary(
      SnapshotRequestSchema,
      toBinary(SnapshotRequestSchema, create(SnapshotRequestSchema, { caseId: 'case', cursor: 'cursor' })),
    );
    expect(page.caseId).toBe('case');
    expect(page.cursor).toBe('cursor');
    const response = create(ProofResponseSchema, {
      result: {
        case: 'value',
        value: { sequence: maximum, leafIndex: maximum - 1n, leafCount: maximum },
      },
    });
    const decoded = fromBinary(ProofResponseSchema, toBinary(ProofResponseSchema, response));
    const proof = protobufValue(decoded.result);
    expect(proof.sequence).toBe(maximum);
    expect(proof.leafCount - proof.leafIndex).toBe(1n);
  });

  it('distinguishes an empty successful seal from an absent response', () => {
    const success = create(SealResponseSchema, { result: { case: 'value', value: {} } });
    const decoded = fromBinary(SealResponseSchema, toBinary(SealResponseSchema, success));
    expect(protobufValue(decoded.result).value).toBeUndefined();
    expect(() => protobufValue(create(SealResponseSchema).result)).toThrow('no result');
  });
});
