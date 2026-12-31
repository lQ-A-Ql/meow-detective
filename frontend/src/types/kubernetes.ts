import type * as Wire from '@/gen/proto/meow/analysis/v1/cluster_pb';
import type { Projected } from '@/lib/api/analysis-projection';
export type KubernetesClusterSummary = Projected<Wire.KubernetesClusterSummary>;
export type KubernetesClusterNode = Projected<Wire.KubernetesClusterNode>;
export type KubernetesClusterArtifact = Projected<Wire.KubernetesClusterArtifact>;
