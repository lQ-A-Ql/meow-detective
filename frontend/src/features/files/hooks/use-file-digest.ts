import { useMutation } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { calculateEvidenceDigest } from '@/lib/api/digest';
import { errorMessage } from '@/lib/errors';
import type { DigestAlgorithm } from '@/types/digest';
import type { EvidenceDigest } from '@/gen/proto/meow/digest/v1/digest_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { create } from '@bufbuild/protobuf';
import { DigestAlgorithm as WireAlgorithm, DigestRequestSchema } from '@/gen/proto/meow/digest/v1/digest_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

interface FileDigestTarget {
  caseId?: string;
  fileId?: string;
  fileRef?: EvidenceRef;
  available: boolean;
}

interface DigestOperation {
  key: string;
  epoch: number;
  attempt: number;
  fileId: string;
  caseId: string;
  fileRef: EvidenceRef;
  algorithm: DigestAlgorithm;
}

/** Keep every mutation terminal state attached to its original selection. */
export function useFileDigest({ caseId, fileId, fileRef, available }: FileDigestTarget) {
  const key =
    available && caseId && fileId && fileRef ? JSON.stringify([caseId, fileId, fileReferenceKey(fileRef)]) : undefined;
  const [selection, setSelection] = useState({ key, epoch: 0 });
  const attempt = useRef(0);
  // Invalidate the previous selection before rendering its children, including A -> B -> A.
  if (selection.key !== key) {
    setSelection({ key, epoch: selection.epoch + 1 });
  }
  const mutation = useMutation<{ operation: DigestOperation; digest: EvidenceDigest }, unknown, DigestOperation>({
    mutationFn: async (operation) => ({
      operation,
      digest: await calculateEvidenceDigest(
        operation.caseId,
        create(DigestRequestSchema, {
          target: { case: 'file', value: operation.fileRef },
          algorithm: {
            md5: WireAlgorithm.MD5,
            sha1: WireAlgorithm.SHA1,
            sha256: WireAlgorithm.SHA256,
            sm3: WireAlgorithm.SM3,
          }[operation.algorithm],
        }),
      ),
    }),
  });
  const operation = mutation.variables;
  const current =
    key !== undefined &&
    selection.key === key &&
    operation?.key === key &&
    operation.epoch === selection.epoch &&
    operation.attempt === attempt.current;
  const result = current && mutation.data?.operation === operation ? mutation.data.digest : undefined;

  return {
    data: result,
    isPending: current && mutation.isPending,
    errorText: current && mutation.error != null ? errorMessage(mutation.error) : undefined,
    available: key !== undefined,
    mutate: (algorithm: DigestAlgorithm) => {
      if (!key || !caseId || !fileId || !fileRef || selection.key !== key) return;
      mutation.mutate({ key, epoch: selection.epoch, attempt: ++attempt.current, caseId, fileRef, fileId, algorithm });
    },
  };
}
