import type { EvidenceDigest as WireDigest } from '@/gen/proto/meow/digest/v1/digest_pb';
import type { DigestResult as WireResult } from '@/gen/proto/meow/digest/v1/list_pb';

export { DigestAlgorithm as TaskDigestAlgorithm } from '@/gen/proto/meow/digest/v1/digest_pb';
export type { EvidenceDigest as TaskEvidenceDigest } from '@/gen/proto/meow/digest/v1/digest_pb';

export type DigestScope = 'containerFile' | 'containerSet' | 'logicalDisk' | 'partition' | 'file' | 'derivedEvidence';

export type DigestAlgorithm = 'md5' | 'sha1' | 'sha256' | 'sm3';

export type EvidenceDigest = Omit<WireDigest, '$typeName' | 'scope' | 'algorithm' | 'status'> & {
  scope: DigestScope;
  algorithm: DigestAlgorithm;
  status: 'running' | 'completed' | 'cancelled' | 'failed';
};

export type DigestResult = Omit<WireResult, '$typeName' | 'digest'> & {
  digest: EvidenceDigest;
};
