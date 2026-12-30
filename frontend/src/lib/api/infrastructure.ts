import type { InfrastructureGraph } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import {
  GetInfrastructureGraphRequestSchema,
  GetInfrastructureGraphResponseSchema,
  ListStorageObjectsRequestSchema,
  ListStorageObjectsResponseSchema,
  ListClusterScopesRequestSchema,
  ListClusterScopesResponseSchema,
  RecordTopologyJudgmentRequestSchema,
  RecordTopologyJudgmentResponseSchema,
  type TopologyJudgment,
  type InfrastructureGraph as InfrastructureGraphMessage,
} from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import { requireFileReference } from '@/lib/evidence-reference';
import { protobufValue } from './protobuf';
import type { InfrastructureEvidence, InfrastructureGraphNode } from '@/types/models';
import { DiscoverStorageRequestSchema, RunReferenceResponseSchema } from '@/gen/proto/meow/structure/v1/run_pb';
import { runReference } from './structure-codec';
import type { SourceCaptureRef } from '@/gen/proto/meow/common/v1/identity_pb';
import {
  GetStorageRangePlanRequestSchema,
  GetStorageRangePlanResponseSchema,
} from '@/gen/proto/meow/infrastructure/v1/storage_range_pb';

export async function getStorageRangePlan(
  caseId: string,
  sourceId: string,
  revision: bigint,
  start: bigint,
  length: bigint,
) {
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.GET_STORAGE_RANGE_PLAN,
    GetStorageRangePlanRequestSchema,
    { caseId, sourceId, revision, start, length },
    GetStorageRangePlanResponseSchema,
  );
  return protobufValue(response.result);
}

export async function listClusterScopes(caseId: string, includeHistory: boolean, beforeSequence?: bigint) {
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.LIST_CLUSTER_SCOPES,
    ListClusterScopesRequestSchema,
    { caseId, includeHistory, beforeSequence },
    ListClusterScopesResponseSchema,
  );
  return protobufValue(response.result);
}

export async function recordTopologyJudgment(caseId: string, judgment: Omit<TopologyJudgment, '$typeName'>) {
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.RECORD_JUDGMENT,
    RecordTopologyJudgmentRequestSchema,
    { caseId, judgment },
    RecordTopologyJudgmentResponseSchema,
  );
  return protobufValue(response.result);
}

export async function listStorageObjects(
  caseId: string,
  includeHistory: boolean,
  beforeSequence?: bigint,
  versionId?: string,
) {
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.LIST_STORAGE_OBJECTS,
    ListStorageObjectsRequestSchema,
    { caseId, includeHistory, beforeSequence, versionId },
    ListStorageObjectsResponseSchema,
  );
  return protobufValue(response.result);
}

export interface StorageInputSelection {
  capture: SourceCaptureRef;
  ranges: { start: bigint; length: bigint }[];
}

export type StorageSubmission =
  { mode: 'automatic' | 'inspect'; inputs: StorageInputSelection[] } | { mode: 'selected'; planId: string };

export async function discoverStorage(caseId: string, request: StorageSubmission) {
  const inputs = request.mode === 'selected' ? [] : request.inputs;
  const windows = inputs.flatMap(({ capture, ranges }) =>
    ranges.length ? [{ sourceId: capture.source!.sourceId, ranges }] : [],
  );
  const publication =
    request.mode === 'selected' ? { case: request.mode, value: request.planId } : { case: request.mode, value: {} };
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.DISCOVER_STORAGE,
    DiscoverStorageRequestSchema,
    {
      caseId,
      captures: inputs.map((input) => input.capture),
      clientRequestKey: crypto.randomUUID(),
      selection: { windows, publication },
    },
    RunReferenceResponseSchema,
  );
  return runReference(protobufValue(response.result));
}

function evidence(value: InfrastructureEvidence): InfrastructureEvidence {
  return { ...value, evidenceRef: value.evidenceRef ? requireFileReference(value.evidenceRef) : undefined };
}

function domain(value: string): InfrastructureGraphNode['domain'] {
  if (value === 'environment' || value === 'storage' || value === 'analysis' || value === 'network') return value;
  throw new Error('Infrastructure graph domain is invalid');
}

export function infrastructureGraph(graph: InfrastructureGraphMessage): InfrastructureGraph {
  return {
    ...graph,
    nodes: graph.nodes.map((node) => ({ ...node, domain: domain(node.domain), evidence: node.evidence.map(evidence) })),
    edges: graph.edges.map((edge) => ({ ...edge, evidence: edge.evidence.map(evidence) })),
    networkFacts: graph.networkFacts.map((fact) => ({ ...fact, evidenceRef: requireFileReference(fact.evidenceRef) })),
  };
}

export async function getInfrastructureGraph(caseId: string): Promise<InfrastructureGraph> {
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.GET_GRAPH,
    GetInfrastructureGraphRequestSchema,
    { caseId },
    GetInfrastructureGraphResponseSchema,
  );
  return infrastructureGraph(protobufValue(response.result));
}
