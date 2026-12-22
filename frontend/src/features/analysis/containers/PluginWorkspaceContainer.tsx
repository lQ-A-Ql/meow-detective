import type { PluginModule } from '@/types/models';
import { errorMessage } from '@/lib/errors';
import { useRunPluginExtraction } from '@/features/analysis/hooks';
import { StructureRunStatusView } from '@/features/structure-runs';
import { PluginWorkspaceView } from '../components/PluginWorkspaceView';
import { PluginModulePanelContainer } from './PluginModulePanelContainer';
import type { ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

interface PluginWorkspaceContainerProps {
  dataSourceId: string;
  module?: PluginModule;
  loadContextKey: string;
  result?: ReceiptRef;
}

export function PluginWorkspaceContainer({
  dataSourceId,
  module,
  loadContextKey,
  result,
}: PluginWorkspaceContainerProps) {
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
        <PluginModulePanelContainer
          dataSourceId={dataSourceId}
          result={result}
          module={module}
          loadContextKey={loadContextKey}
        />
      ) : null}
    </PluginWorkspaceView>
  );
}
