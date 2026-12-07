import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  GraphEdgeType,
  GraphNodeType,
  GraphQueryResultSchema,
  GraphSnapshotSchema,
} from '@/gen/proto/meow/graph/v1/graph_pb';
import { graphQueryInput, graphQueryResult, graphSnapshot } from '@/lib/api/graph-codec';

describe('graph Protobuf codec', () => {
  it('decodes nodes, edges, and query metadata from generated messages', () => {
    const message = create(GraphQueryResultSchema, {
      nodes: [
        {
          id: 'node-1',
          caseId: 'case',
          nodeType: GraphNodeType.FILE,
          label: 'evidence.txt',
          summary: 'catalog file',
          tags: ['evidence'],
          createdAt: '2026-12-07T00:00:00Z',
        },
      ],
      edges: [
        {
          id: 'edge-1',
          caseId: 'case',
          sourceId: 'node-1',
          targetId: 'node-2',
          edgeType: GraphEdgeType.REFERENCES,
          confidence: 0.75,
          createdAt: '2026-12-07T00:00:01Z',
        },
      ],
      nodeCount: 1,
      edgeCount: 1,
      truncated: false,
      maxDepthReached: 1,
      dataSourceIds: ['source-1'],
      projectionStatus: 'ready',
    });
    const decoded = fromBinary(GraphQueryResultSchema, toBinary(GraphQueryResultSchema, message));
    expect(graphQueryResult(decoded)).toMatchObject({
      nodes: [{ id: 'node-1', nodeType: 'file' }],
      edges: [{ id: 'edge-1', edgeType: 'references', confidence: 0.75 }],
      nodeCount: 1,
      dataSourceIds: ['source-1'],
      projectionStatus: 'ready',
    });
  });

  it('decodes snapshot counters and maps query edge names', () => {
    const message = create(GraphSnapshotSchema, {
      nodeCountByType: { file: 2n, artifact: 1n },
      edgeCountByType: { references: 3n },
      totalNodes: 3n,
      totalEdges: 3n,
      density: 1,
      largestComponentSize: 3n,
      dataSourceCount: 1,
      crossSourceEntityCount: 0n,
      crossSourceEdgeCount: 0n,
      seedIds: ['node-1'],
      projectionStatus: 'missing',
    });
    const decoded = fromBinary(GraphSnapshotSchema, toBinary(GraphSnapshotSchema, message));
    expect(graphSnapshot(decoded)).toMatchObject({
      nodeCountByType: { file: 2n, artifact: 1n },
      totalNodes: 3n,
      seedIds: ['node-1'],
      projectionStatus: 'missing',
    });
    expect(
      graphQueryInput({
        startIds: ['node-1'],
        edgeTypes: ['references', 'correlatesWith'],
        maxDepth: 2,
        limit: 10,
        edgeLimit: 20,
      }),
    ).toMatchObject({
      edgeTypes: ['references', 'correlatesWith'],
    });
  });

  it('preserves every uint64 snapshot counter through binary decoding', () => {
    const maximum = (1n << 64n) - 1n;
    const aboveSafeInteger = 9_007_199_254_740_993n;
    const encoded = toBinary(
      GraphSnapshotSchema,
      create(GraphSnapshotSchema, {
        nodeCountByType: { file: maximum },
        edgeCountByType: { references: aboveSafeInteger },
        totalNodes: maximum,
        totalEdges: aboveSafeInteger,
        largestComponentSize: maximum - 1n,
        crossSourceEntityCount: aboveSafeInteger + 2n,
        crossSourceEdgeCount: maximum - 2n,
        projectionStatus: 'ready',
      }),
    );
    const snapshot = graphSnapshot(fromBinary(GraphSnapshotSchema, encoded));
    expect(snapshot.nodeCountByType.file).toBe(maximum);
    expect(snapshot.edgeCountByType.references).toBe(aboveSafeInteger);
    expect(snapshot.totalNodes).toBe(maximum);
    expect(snapshot.totalEdges).toBe(aboveSafeInteger);
    expect(snapshot.largestComponentSize).toBe(maximum - 1n);
    expect(snapshot.crossSourceEntityCount).toBe(aboveSafeInteger + 2n);
    expect(snapshot.crossSourceEdgeCount).toBe(maximum - 2n);
  });

  it('rejects unspecified and unknown graph node and edge kinds', () => {
    for (const nodeType of [GraphNodeType.UNSPECIFIED, 99 as GraphNodeType]) {
      expect(() =>
        graphQueryResult(
          fromBinary(
            GraphQueryResultSchema,
            toBinary(GraphQueryResultSchema, create(GraphQueryResultSchema, { nodes: [{ id: 'node', nodeType }] })),
          ),
        ),
      ).toThrow('graph node type is unspecified');
    }
    for (const edgeType of [GraphEdgeType.UNSPECIFIED, 99 as GraphEdgeType]) {
      expect(() =>
        graphQueryResult(
          fromBinary(
            GraphQueryResultSchema,
            toBinary(GraphQueryResultSchema, create(GraphQueryResultSchema, { edges: [{ id: 'edge', edgeType }] })),
          ),
        ),
      ).toThrow('graph edge type is unspecified');
    }
  });
});
