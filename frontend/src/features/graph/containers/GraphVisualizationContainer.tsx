import { GraphVisualizationSection } from '@/features/graph/containers/GraphVisualizationSectionContainer';
import { useGraphVisualizationModel } from '@/features/graph/use-graph-visualization-model';

export function GraphVisualizationContainer() {
  const model = useGraphVisualizationModel();
  return <GraphVisualizationSection model={model} />;
}
