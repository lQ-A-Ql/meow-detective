import { useEffect, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEvidenceTask } from '@/features/jobs/hooks/use-evidence-task';
import { listEvidenceDigests } from '@/lib/api/digest';
import type { DataSourceSummary, FileEntryRow } from '@/types/models';
import type { DigestAlgorithm, DigestScope } from '@/types/digest';
import { parseSourceScopedFileId } from '../source-scoped-file-id';
import { create } from '@bufbuild/protobuf';
import { DigestAlgorithm as WireAlgorithm, DigestRequestSchema } from '@/gen/proto/meow/digest/v1/digest_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

export const DIGEST_SCOPES: DigestScope[] = [
  'containerFile',
  'containerSet',
  'logicalDisk',
  'partition',
  'file',
  'derivedEvidence',
];
export function useEvidenceDigestModel(
  caseId: string | undefined,
  file: FileEntryRow | undefined,
  source: DataSourceSummary | undefined,
  partitionIndex?: number,
) {
  const scoped = parseSourceScopedFileId(file?.id);
  const sourceId = scoped?.sourceId ?? source?.id;
  const sourceRevision = source?.capture?.source;
  const owner = JSON.stringify([
    caseId,
    sourceId,
    sourceRevision?.revision.toString(),
    fileReferenceKey(file?.evidenceRef),
    partitionIndex,
  ]);
  const [selection, setSelection] = useState<{ owner: string; scope: DigestScope }>({ owner, scope: 'file' });
  const [forceSelection, setForceSelection] = useState({ owner, force: false });
  const scope = selection.owner === owner ? selection.scope : 'file';
  const forceRecompute = forceSelection.owner === owner ? forceSelection.force : false;
  const task = useEvidenceTask(caseId, owner);
  const cache = useQueryClient();
  const historyKey = ['evidence-digests', caseId, sourceId, owner];
  const history = useQuery({
    queryKey: historyKey,
    enabled: !!caseId && !!sourceId,
    retry: false,
    queryFn: () =>
      listEvidenceDigests({
        caseId: caseId!,
        dataSourceId: sourceId!,
        fileId: file?.id,
        partitionIndex,
      }),
  });
  useEffect(() => {
    if (task.task?.state !== 'completed') return;
    void cache.invalidateQueries({ queryKey: ['evidence-digests', caseId, sourceId] });
    if (task.request?.kind === 'digest' && task.request.request.algorithm === WireAlgorithm.SHA256) {
      void cache.invalidateQueries({ queryKey: ['files'] });
    }
  }, [task.task?.state, task.task?.taskId, task.request, cache, caseId, sourceId]);
  const available =
    !!caseId &&
    !!sourceId &&
    !!sourceRevision &&
    (scope !== 'file' || (file?.entryType === 'file' && !!file.evidenceRef)) &&
    (scope !== 'partition' || partitionIndex !== undefined);
  return {
    ...task,
    scope,
    forceRecompute,
    available,
    scopes: DIGEST_SCOPES,
    results: history.data?.filter((result) => result.digest.scope === scope) ?? [],
    historyLoading: history.isFetching,
    historyError: history.error,
    setScope: (scope: DigestScope) => setSelection({ owner, scope }),
    setForceRecompute: (force: boolean) => setForceSelection({ owner, force }),
    calculate: (algorithm: DigestAlgorithm) => {
      if (available && sourceRevision) {
        const algorithms = {
          md5: WireAlgorithm.MD5,
          sha1: WireAlgorithm.SHA1,
          sha256: WireAlgorithm.SHA256,
          sm3: WireAlgorithm.SM3,
        };
        const target =
          scope === 'file' && file?.evidenceRef
            ? { case: 'file' as const, value: file.evidenceRef }
            : scope === 'partition' && partitionIndex !== undefined
              ? { case: 'partition' as const, value: { sourceRevision, partitionIndex } }
              : scope === 'containerFile'
                ? { case: 'containerFile' as const, value: sourceRevision }
                : scope === 'containerSet'
                  ? { case: 'containerSet' as const, value: sourceRevision }
                  : scope === 'logicalDisk'
                    ? { case: 'logicalDisk' as const, value: sourceRevision }
                    : scope === 'derivedEvidence'
                      ? { case: 'derivedEvidence' as const, value: sourceRevision }
                      : undefined;
        if (!target) throw new Error('Digest target is incomplete');
        task.start({
          kind: 'digest',
          request: create(DigestRequestSchema, { target, algorithm: algorithms[algorithm], forceRecompute }),
        });
      }
    },
  };
}
