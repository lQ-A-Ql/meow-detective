import type { MessageInitShape } from '@bufbuild/protobuf';
import {
  ProofRequestSchema,
  ProofResponseSchema,
  SealRequestSchema,
  SealResponseSchema,
  SnapshotRequestSchema,
  SnapshotResponseSchema,
} from '@/gen/proto/meow/ledger/v1/ledger_pb';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';

export async function getLedgerSnapshot(request: MessageInitShape<typeof SnapshotRequestSchema>) {
  const response = await apiClient.requestProto(
    COMMANDS.ledger.GET_LEDGER_SNAPSHOT,
    SnapshotRequestSchema,
    request,
    SnapshotResponseSchema,
  );
  return protobufValue(response.result);
}

export async function sealLedgerBatch(caseId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.ledger.SEAL_LEDGER_BATCH,
    SealRequestSchema,
    { caseId },
    SealResponseSchema,
  );
  return protobufValue(response.result).value;
}

export async function getLedgerProof(request: MessageInitShape<typeof ProofRequestSchema>) {
  const response = await apiClient.requestProto(
    COMMANDS.ledger.GET_LEDGER_PROOF,
    ProofRequestSchema,
    request,
    ProofResponseSchema,
  );
  return protobufValue(response.result);
}
