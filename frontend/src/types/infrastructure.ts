import type {
  InfrastructureGraphNode as Node,
  InfrastructureGraphEdge as Edge,
  InfrastructureEvidence as Evidence,
  InfrastructureGraph as Graph,
  InfrastructureNetworkFact as Fact,
  ProtectionGroup as Group,
  StorageObject as Storage,
} from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export type InfrastructureGraphNode = Omit<Node, '$typeName' | 'domain' | 'evidence'> & {
  domain: 'environment' | 'storage' | 'analysis' | 'network';
  evidence: InfrastructureEvidence[];
};

export type InfrastructureGraphEdge = Omit<Edge, '$typeName' | 'evidence'> & {
  evidence: InfrastructureEvidence[];
};

export type InfrastructureEvidence = Omit<Evidence, '$typeName'>;

export type InfrastructureGraph = Omit<Graph, '$typeName' | 'nodes' | 'edges' | 'networkFacts'> & {
  nodes: InfrastructureGraphNode[];
  edges: InfrastructureGraphEdge[];
  networkFacts: InfrastructureNetworkFact[];
};

export type InfrastructureNetworkFact = Omit<Fact, '$typeName' | 'evidenceRef'> & { evidenceRef: EvidenceRef };

export type ProtectionGroup = Omit<Group, '$typeName'>;
export type StorageObject = Omit<Storage, '$typeName' | 'protection'> & { protection: ProtectionGroup[] };
