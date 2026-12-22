import { useElementSize } from '@/hooks/use-element-size';
import type { GraphVisualizationModel } from '../use-graph-visualization-model';
import { GraphVisualizationSectionView } from '../components/GraphVisualizationSectionView';
import { ForceGraph } from './ForceGraphInteractionContainer';

export function GraphVisualizationSection({ model }: { model: GraphVisualizationModel }) {
  const canvas = useElementSize<HTMLDivElement>();
  return (
    <GraphVisualizationSectionView
      model={model}
      canvasRef={canvas.ref}
      graphCanvas={
        <ForceGraph
          nodes={model.graphData.nodes}
          edges={model.graphData.edges}
          selectedNodeId={model.selectedNodeId}
          selectedEdgeId={model.selectedEdgeId}
          onNodeClick={(node) => model.selectNode(node.id)}
          onNodeDoubleClick={(node) => model.expandNode(node.id, 1)}
          onEdgeClick={(edge) => model.selectEdge(edge.id)}
          onBackgroundClick={model.clearSelection}
          width={canvas.size.width}
          height={canvas.size.height}
          running={model.running}
        />
      }
    />
  );
}
