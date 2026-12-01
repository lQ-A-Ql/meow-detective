/** Complete domain JSON text. Preserve it without converting integers to JavaScript numbers. */
export type EvidenceLineageJson = string;
export type EvidenceLineageU64 = string;

export type EvidenceLineageDirection = 'forward' | 'reverse';
export type EvidenceLineageRelation =
  | 'content_dependency'
  | 'required_input'
  | 'selected_replica'
  | 'native_recovery'
  | 'observation'
  | 'deployment_control'
  | 'corroboration'
  | 'conflict';

export interface EvidenceLineageRequest {
  subjectJson: EvidenceLineageJson;
  direction: EvidenceLineageDirection;
  relations: EvidenceLineageRelation[];
  maxDepth: number;
  /** Maximum node entries per response window: 1..4096. */
  maxNodes: number;
  /** Maximum adjacency/execution rows examined per response window: 1..16384. */
  maxEdges: number;
  /** Maximum entries of every kind per response: 1..256. */
  pageSize: number;
  pageBytes: number;
  includeExecution: boolean;
  cursor?: string;
}

export type EvidenceLineageStopReason =
  'page_size' | 'page_bytes' | 'node_budget' | 'edge_budget' | 'depth_limit' | 'traversal_limit';

export type EvidenceLineageEntry =
  | {
      kind: 'node';
      referenceJson: EvidenceLineageJson;
      depth: number;
      availabilityJson: EvidenceLineageJson;
      linked: boolean;
    }
  | {
      kind: 'fact';
      identityJson: EvidenceLineageJson;
      contentSha256: string;
      definitionJson: EvidenceLineageJson;
      relation: EvidenceLineageRelation;
      ledgerSequence: EvidenceLineageU64;
    }
  | { kind: 'support'; linkJson: EvidenceLineageJson }
  | { kind: 'execution'; linkJson: EvidenceLineageJson };

export interface EvidenceLineagePage {
  subjectJson: EvidenceLineageJson;
  manifestSha256: string;
  highWater: EvidenceLineageU64;
  entries: EvidenceLineageEntry[];
  nodesVisited: EvidenceLineageU64;
  edgesVisited: EvidenceLineageU64;
  stopReasons: EvidenceLineageStopReason[];
  nextCursor?: string;
}
