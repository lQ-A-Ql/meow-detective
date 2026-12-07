import {
  GetGraphSnapshotRequestSchema,
  GetGraphSnapshotResponseSchema,
  GetNodeNeighborhoodRequestSchema,
  GetNodeNeighborhoodResponseSchema,
  GetProvenanceChainRequestSchema,
  GetProvenanceChainResponseSchema,
  ListGraphNodesRequestSchema,
  ListGraphNodesResponseSchema,
  QueryGraphRequestSchema,
  QueryGraphResponseSchema,
} from '@/gen/proto/meow/graph/v1/graph_pb';
import type { GraphNode, GraphProvenanceEntry, GraphQuery, GraphQueryResult, GraphSnapshot } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import { graphNode, graphProvenance, graphQueryInput, graphQueryResult, graphSnapshot } from './graph-codec';
import { protobufValue } from './protobuf';

export async function getGraphSnapshot(caseId: string): Promise<GraphSnapshot> {
  const response = await apiClient.requestProto(
    COMMANDS.graph.GET_GRAPH_SNAPSHOT,
    GetGraphSnapshotRequestSchema,
    { caseId },
    GetGraphSnapshotResponseSchema,
  );
  return graphSnapshot(protobufValue(response.result));
}

export async function queryGraph(caseId: string, query: GraphQuery): Promise<GraphQueryResult> {
  const response = await apiClient.requestProto(
    COMMANDS.graph.QUERY_GRAPH,
    QueryGraphRequestSchema,
    { caseId, query: graphQueryInput(query) },
    QueryGraphResponseSchema,
  );
  return graphQueryResult(protobufValue(response.result));
}

export async function listGraphNodes(caseId: string, limit = 100, offset = 0): Promise<GraphNode[]> {
  const response = await apiClient.requestProto(
    COMMANDS.graph.LIST_GRAPH_NODES,
    ListGraphNodesRequestSchema,
    { caseId, limit, offset },
    ListGraphNodesResponseSchema,
  );
  return protobufValue(response.result).nodes.map(graphNode);
}

export async function getNodeNeighborhood(caseId: string, nodeId: string, depth?: number): Promise<GraphQueryResult> {
  const response = await apiClient.requestProto(
    COMMANDS.graph.GET_NODE_NEIGHBORHOOD,
    GetNodeNeighborhoodRequestSchema,
    { caseId, nodeId, depth: depth ?? 1 },
    GetNodeNeighborhoodResponseSchema,
  );
  return graphQueryResult(protobufValue(response.result));
}

export async function getProvenanceChain(caseId: string, edgeId: string): Promise<GraphProvenanceEntry[]> {
  const response = await apiClient.requestProto(
    COMMANDS.graph.GET_PROVENANCE_CHAIN,
    GetProvenanceChainRequestSchema,
    { caseId, edgeId },
    GetProvenanceChainResponseSchema,
  );
  return protobufValue(response.result).entries.map(graphProvenance);
}
