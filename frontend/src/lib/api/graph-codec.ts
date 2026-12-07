import {
  GraphEdgeType as WireEdgeType,
  GraphNodeType as WireNodeType,
  type GraphEdge as WireEdge,
  type GraphNode as WireNode,
  type GraphProvenanceEntry as WireProvenance,
  type GraphQueryResult as WireQueryResult,
  type GraphSnapshot as WireSnapshot,
} from '@/gen/proto/meow/graph/v1/graph_pb';
import type {
  EdgeType,
  GraphEdge,
  GraphNode,
  GraphProvenanceEntry,
  GraphQueryResult,
  GraphSnapshot,
  GraphQuery,
  NodeType,
} from '@/types/models';

function nodeType(value: WireNodeType): NodeType {
  switch (value) {
    case WireNodeType.FILE:
      return 'file';
    case WireNodeType.ARTIFACT:
      return 'artifact';
    case WireNodeType.TIMELINE_EVENT:
      return 'timelineEvent';
    case WireNodeType.ENTITY:
      return 'entity';
    case WireNodeType.LEAD:
      return 'lead';
    case WireNodeType.NOTEBOOK_ENTRY:
      return 'notebookEntry';
    default:
      throw new Error('graph node type is unspecified');
  }
}

function edgeType(value: WireEdgeType): EdgeType {
  switch (value) {
    case WireEdgeType.CONTAINS:
      return 'contains';
    case WireEdgeType.REFERENCES:
      return 'references';
    case WireEdgeType.CORRELATES_WITH:
      return 'correlatesWith';
    case WireEdgeType.DERIVES_FROM:
      return 'derivesFrom';
    case WireEdgeType.PRECEDES:
      return 'precedes';
    case WireEdgeType.CITES:
      return 'cites';
    case WireEdgeType.ANNOTATES:
      return 'annotates';
    default:
      throw new Error('graph edge type is unspecified');
  }
}

export function graphNode(value: WireNode): GraphNode {
  return {
    id: value.id,
    caseId: value.caseId,
    nodeType: nodeType(value.nodeType),
    label: value.label,
    summary: value.summary,
    tags: value.tags,
    createdAt: value.createdAt,
  };
}

export function graphEdge(value: WireEdge): GraphEdge {
  return {
    id: value.id,
    caseId: value.caseId,
    sourceId: value.sourceId,
    targetId: value.targetId,
    edgeType: edgeType(value.edgeType),
    confidence: value.confidence,
    provenance: value.provenance,
    createdAt: value.createdAt,
  };
}

export function graphQueryResult(value: WireQueryResult): GraphQueryResult {
  return {
    nodes: value.nodes.map(graphNode),
    edges: value.edges.map(graphEdge),
    nodeCount: value.nodeCount,
    edgeCount: value.edgeCount,
    truncated: value.truncated,
    maxDepthReached: value.maxDepthReached,
    dataSourceIds: value.dataSourceIds,
    projectionStatus: value.projectionStatus as GraphQueryResult['projectionStatus'],
  };
}

export function graphSnapshot(value: WireSnapshot): GraphSnapshot {
  return {
    nodeCountByType: value.nodeCountByType,
    edgeCountByType: value.edgeCountByType,
    totalNodes: value.totalNodes,
    totalEdges: value.totalEdges,
    density: value.density,
    largestComponentSize: value.largestComponentSize,
    dataSourceCount: value.dataSourceCount,
    crossSourceEntityCount: value.crossSourceEntityCount,
    crossSourceEdgeCount: value.crossSourceEdgeCount,
    seedIds: value.seedIds,
    projectionBuiltAt: value.projectionBuiltAt,
    projectionStatus: value.projectionStatus as GraphSnapshot['projectionStatus'],
  };
}

export function graphProvenance(value: WireProvenance): GraphProvenanceEntry {
  return {
    edgeId: value.edgeId,
    sourceRuleId: value.sourceRuleId,
    sourceParser: value.sourceParser,
    extractionTimestamp: value.extractionTimestamp,
    parserVersion: value.parserVersion,
  };
}

export function graphQueryInput(value: GraphQuery) {
  return {
    startIds: value.startIds,
    edgeTypes: value.edgeTypes,
    maxDepth: value.maxDepth,
    confidenceFloor: value.confidenceFloor,
    limit: value.limit,
    edgeLimit: value.edgeLimit,
  };
}
