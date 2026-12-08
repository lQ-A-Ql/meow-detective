import type { PluginModule } from '@/types/models';
import { errorMessage } from '@/lib/errors';
import { useRunPluginExtraction } from '@/features/analysis/hooks';
import { StructureRunStatusView } from '@/features/structure-runs/StructureRunStatusView';
import { PluginWorkspaceView } from '../components/PluginWorkspaceView';
import { PluginModulePanel } from './PluginModulePanel';

interface PluginWorkspaceContainerProps {
  dataSourceId: string;
  module?: PluginModule;
  loadContextKey: string;
}

export function PluginWorkspaceContainer({ dataSourceId, module, loadContextKey }: PluginWorkspaceContainerProps) {
  const run = useRunPluginExtraction(dataSourceId);
  return (
    <PluginWorkspaceView
      running={run.running}
      error={run.error ? errorMessage(run.error) : undefined}
      onRun={() => run.mutate({ dataSourceId })}
    >
      {run.reference ? (
        <StructureRunStatusView model={run.status} expanded={run.expanded} onExpandedChange={run.setExpanded} />
      ) : null}
      {module ? (
        <PluginModulePanel dataSourceId={dataSourceId} module={module} loadContextKey={loadContextKey} />
      ) : null}
    </PluginWorkspaceView>
  );
}
