import type { InfrastructureGraph, StorageRangePlan, StorageRangePlanRequest } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import {
  GetInfrastructureGraphRequestSchema,
  GetInfrastructureGraphResponseSchema,
  type InfrastructureGraph as InfrastructureGraphMessage,
} from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import {
  GetStorageRangePlanRequestSchema,
  GetStorageRangePlanResponseSchema,
} from '@/gen/proto/meow/infrastructure/v1/storage_range_pb';
import { requireFileReference } from '@/lib/evidence-reference';
import { protobufValue } from './protobuf';
import { storageRangePlan } from './storage-range-codec';
import type { InfrastructureEvidence, InfrastructureGraphNode } from '@/types/models';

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

export async function getStorageRangePlan(request: StorageRangePlanRequest): Promise<StorageRangePlan> {
  const response = await apiClient.requestProto(
    COMMANDS.infrastructure.GET_STORAGE_RANGE_PLAN,
    GetStorageRangePlanRequestSchema,
    request,
    GetStorageRangePlanResponseSchema,
  );
  return storageRangePlan(protobufValue(response.result));
}
