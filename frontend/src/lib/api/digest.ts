import { COMMANDS } from './commands';
import { apiClient } from './client';
import { getEvidenceTask, startEvidenceTask } from './evidence-tasks';
import { create } from '@bufbuild/protobuf';
import {
  DigestAlgorithm as WireDigestAlgorithm,
  DigestRequestSchema,
  DigestScope as WireDigestScope,
  DigestStatus as WireDigestStatus,
  type DigestRequest,
} from '@/gen/proto/meow/digest/v1/digest_pb';
import { ListDigestResultsRequestSchema, ListDigestResultsResponseSchema } from '@/gen/proto/meow/digest/v1/list_pb';
import type { DigestAlgorithm, DigestResult, DigestScope } from '@/types/digest';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { requireFileReference } from '@/lib/evidence-reference';
import { protobufValue } from './protobuf';

export async function calculateEvidenceDigest(caseId: string, request: DigestRequest) {
  let task = await startEvidenceTask(caseId, { kind: 'digest', request: create(DigestRequestSchema, request) });
  while (task.state === 'queued' || task.state === 'running' || task.state === 'cancelling') {
    await new Promise<void>((resolve) => {
      const poll = window.setInterval(() => {
        window.clearInterval(poll);
        resolve();
      }, 250);
    });
    task = await getEvidenceTask(caseId, task.taskId);
  }
  if (task.result?.kind === 'digest') return task.result.result;
  throw {
    code: task.errorCode ?? 'digest_failed',
    category: task.state === 'cancelled' ? 'cancelled' : 'internal',
    message: 'Evidence digest task did not complete',
  };
}

export function listEvidenceDigests(request: {
  caseId: string;
  dataSourceId: string;
  fileRef?: EvidenceRef;
  partitionIndex?: number;
}): Promise<DigestResult[]> {
  return apiClient
    .requestProto(
      COMMANDS.files.LIST_EVIDENCE_DIGESTS,
      ListDigestResultsRequestSchema,
      {
        caseId: request.caseId,
        dataSourceId: request.dataSourceId,
        fileRef: request.fileRef ? requireFileReference(request.fileRef) : undefined,
        partitionIndex: request.partitionIndex,
      },
      ListDigestResultsResponseSchema,
    )
    .then((response) =>
      protobufValue(response.result).results.map((result) => {
        const digest = result.digest;
        if (!digest) throw new Error('Digest history result omitted its digest');
        return {
          digest: {
            scope: digestScope(digest.scope),
            algorithm: digestAlgorithm(digest.algorithm),
            value: digest.value,
            byteLength: digest.byteLength,
            status: digestStatus(digest.status),
          },
          inputFingerprint: result.inputFingerprint,
          stale: result.stale,
        };
      }),
    );
}

function digestScope(value: WireDigestScope): DigestScope {
  const values: Partial<Record<WireDigestScope, DigestScope>> = {
    [WireDigestScope.CONTAINER_FILE]: 'containerFile',
    [WireDigestScope.CONTAINER_SET]: 'containerSet',
    [WireDigestScope.LOGICAL_DISK]: 'logicalDisk',
    [WireDigestScope.PARTITION]: 'partition',
    [WireDigestScope.FILE]: 'file',
    [WireDigestScope.DERIVED_EVIDENCE]: 'derivedEvidence',
  };
  const result = values[value];
  if (!result) throw new Error('digest scope is unspecified');
  return result;
}

function digestAlgorithm(value: WireDigestAlgorithm): DigestAlgorithm {
  const values: Partial<Record<WireDigestAlgorithm, DigestAlgorithm>> = {
    [WireDigestAlgorithm.MD5]: 'md5',
    [WireDigestAlgorithm.SHA1]: 'sha1',
    [WireDigestAlgorithm.SHA256]: 'sha256',
    [WireDigestAlgorithm.SM3]: 'sm3',
  };
  const result = values[value];
  if (!result) throw new Error('digest algorithm is unspecified');
  return result;
}

function digestStatus(value: WireDigestStatus): DigestResult['digest']['status'] {
  const values: Partial<Record<WireDigestStatus, DigestResult['digest']['status']>> = {
    [WireDigestStatus.RUNNING]: 'running',
    [WireDigestStatus.COMPLETED]: 'completed',
    [WireDigestStatus.CANCELLED]: 'cancelled',
    [WireDigestStatus.FAILED]: 'failed',
  };
  const result = values[value];
  if (!result) throw new Error('digest status is unspecified');
  return result;
}
