import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { afterEach, describe, expect, it } from 'vitest';
import { SourceRevisionRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { CarvingRequestSchema } from '@/gen/proto/meow/carving/tasks/v1/tasks_pb';
import { ContentIndexRequestSchema } from '@/gen/proto/meow/content/index/v1/index_pb';
import { DigestAlgorithm, DigestRequestSchema } from '@/gen/proto/meow/digest/v1/digest_pb';
import { NestedImportRequestSchema, NestedMaterializedSchema } from '@/gen/proto/meow/nested/v1/nested_pb';
import { EvidenceTaskResultSchema } from '@/gen/proto/meow/tasks/result/v1/result_pb';
import { RegistrySearchRequestSchema } from '@/gen/proto/meow/registry/search/v1/search_pb';
import { EvidenceTaskKind, EvidenceTaskSchema, EvidenceTaskState } from '@/gen/proto/meow/tasks/v1/tasks_pb';
import { EvidenceTaskRequestSchema } from '@/gen/proto/meow/tasks/request/v1/request_pb';
import { evidenceTask, taskRequest } from '@/lib/api/evidence-task-codec';
import { readStoredDigestTaskOwner, writeStoredDigestTaskOwner } from '@/features/jobs/digest-task-owner-storage';
import type { EvidenceTaskRequest } from '@/types/evidenceTask';

const sourceRevision = create(SourceRevisionRefSchema, {
  caseId: 'case',
  sourceId: 'source',
  revision: 18446744073709551615n,
});
const fileRef = create(EvidenceRefSchema, {
  target: {
    case: 'file',
    value: {
      generation: { sourceRevision, generation: 'catalog' },
      fileEntryId: '42',
    },
  },
});
const digestRequest = create(DigestRequestSchema, {
  algorithm: DigestAlgorithm.SHA256,
  forceRecompute: true,
  target: { case: 'file', value: fileRef },
});

function task() {
  return create(EvidenceTaskSchema, {
    caseId: 'case',
    taskId: 'task',
    kind: EvidenceTaskKind.DIGEST,
    state: EvidenceTaskState.RUNNING,
    input: {
      identity: {
        case: 'source',
        value: {
          binding: {
            capture: { source: sourceRevision, acquisitionId: 'acquisition' },
            scopeFingerprint: new Uint8Array(32).fill(17),
            generationIdentity: 'catalog',
            dependencies: [sourceRevision],
          },
          inputFingerprint: 'file-fingerprint',
        },
      },
    },
    bytesProcessed: 9007199254740993n,
    totalBytes: 18446744073709551615n,
  });
}

afterEach(() => window.localStorage.clear());

describe('EvidenceTask Protobuf', () => {
  it('encodes all six task branches with complete references and integer precision', () => {
    const carving = create(CarvingRequestSchema, {
      sourceRevision,
      offset: 9007199254740993n,
      length: 0n,
    });
    const requests: EvidenceTaskRequest[] = [
      { kind: 'carvePng', request: carving },
      { kind: 'carveZip', request: carving },
      { kind: 'digest', request: digestRequest },
      { kind: 'nestedImport', request: create(NestedImportRequestSchema, { fileRef }) },
      { kind: 'contentIndex', request: create(ContentIndexRequestSchema, { sourceRevision }) },
      {
        kind: 'registrySearch',
        request: create(RegistrySearchRequestSchema, { fileRef, sessionId: 'session', query: 'query' }),
      },
    ];
    for (const input of requests) {
      const wire = taskRequest(input);
      const decoded = fromBinary(EvidenceTaskRequestSchema, toBinary(EvidenceTaskRequestSchema, wire));
      expect(decoded.task.case).toBe(input.kind);
      expect(decoded.task.value).toEqual(input.request);
    }
    const encoded = taskRequest(requests[0]);
    if (encoded.task.case !== 'carvePng') throw new Error('Carving request required');
    expect(encoded.task.value.offset).toBe(9007199254740993n);
    expect(encoded.task.value.length).toBe(0n);
  });

  it('retains the actual input binding and rejects a task from another case', () => {
    const wire = task();
    const result = evidenceTask(fromBinary(EvidenceTaskSchema, toBinary(EvidenceTaskSchema, wire)));
    expect(result.bytesProcessed).toBe(9007199254740993n);
    expect(result.totalBytes).toBe(18446744073709551615n);
    expect(result.input).toEqual(wire.input);
    wire.caseId = 'other';
    expect(() => evidenceTask(wire)).toThrow('Evidence task identity is incomplete');
  });

  it('stores generated request and task values through canonical ProtoJSON', () => {
    const wire = task();
    const request: EvidenceTaskRequest = { kind: 'digest', request: digestRequest };
    writeStoredDigestTaskOwner({
      caseId: 'case',
      contextKey: 'file:42',
      taskId: 'task',
      request,
      task: evidenceTask(wire),
      updatedAt: 1,
    });
    const stored = readStoredDigestTaskOwner('case', 'file:42');
    expect(stored?.request).toEqual(request);
    expect(stored?.task?.wire).toEqual(wire);
    expect(readStoredDigestTaskOwner('other', 'file:42')).toBeUndefined();
    expect(window.localStorage.getItem('meow-detective.digest-task-owners.protobuf')).toContain(
      '"bytesProcessed":"9007199254740993"',
    );
  });

  it('rejects a result branch that differs from the task kind', () => {
    const wire = task();
    wire.result = create(EvidenceTaskSchema, {
      result: { result: { case: 'contentIndex', value: { expected: 1n, complete: true } } },
    }).result;
    expect(() => evidenceTask(wire)).toThrow('Evidence task result kind does not match');
  });

  it('requires nested lineage from the same input source before returning a materialized result', () => {
    const wire = task();
    wire.kind = EvidenceTaskKind.NESTED_IMPORT;
    wire.state = EvidenceTaskState.COMPLETED;
    const materialized = create(NestedMaterializedSchema, {
      derivedDataSourceId: 'nested',
      importState: 'ready',
      lineage: {
        parentFileRef: fileRef,
        nestedFilePath: '/disk.vhd',
        derivedDataSourceId: 'nested',
        offset: 9_007_199_254_740_993n,
        length: 4096n,
        probeKind: 'vhd-fixed',
      },
    });
    wire.result = create(EvidenceTaskResultSchema, {
      result: { case: 'nestedImport', value: materialized },
    });
    const decoded = evidenceTask(fromBinary(EvidenceTaskSchema, toBinary(EvidenceTaskSchema, wire)));
    if (decoded.result?.kind !== 'nestedImport') throw new Error('Nested result is required');
    expect(decoded.result.result.lineage.offset).toBe(9_007_199_254_740_993n);
    expect(decoded.result.result.lineage.parentFileRef).toEqual(fileRef);
    const branch = wire.result.result;
    if (branch.case !== 'nestedImport') throw new Error('Nested result is required');
    const output = branch.value;
    const lineage = output.lineage;
    if (!lineage) throw new Error('Nested lineage is required');
    output.lineage = undefined;
    expect(() => evidenceTask(wire)).toThrow('Nested materialization lineage is incomplete');
    output.lineage = lineage;
    lineage.derivedDataSourceId = 'another-nested';
    expect(() => evidenceTask(wire)).toThrow('Nested materialization lineage does not match its input');
    lineage.derivedDataSourceId = 'nested';
    lineage.parentFileRef = create(EvidenceRefSchema, {
      target: {
        case: 'file',
        value: {
          generation: {
            sourceRevision: { ...sourceRevision, revision: sourceRevision.revision - 1n },
            generation: 'catalog',
          },
          fileEntryId: '42',
        },
      },
    });
    expect(() => evidenceTask(wire)).toThrow('Nested materialization lineage does not match its input');
    lineage.parentFileRef = undefined;
    expect(() => evidenceTask(wire)).toThrow('File evidence reference is required');
  });
});
