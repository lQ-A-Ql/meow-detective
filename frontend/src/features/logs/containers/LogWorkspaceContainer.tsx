import { LogPanelContainer } from './LogPanelContainer';
import { LogWorkspaceView } from '../components/LogWorkspaceView';
import { useLogWorkspaceModel } from '../use-log-workspace-model';

export function LogWorkspaceContainer() {
  const model = useLogWorkspaceModel();
  return (
    <LogWorkspaceView
      model={model}
      renderPanel={(level) => (
        <LogPanelContainer
          level={level}
          rows={model.buffer.rows[level]}
          selected={model.selected}
          onSelect={model.select}
          status={model.buffer.latest?.pages.find((page) => page.level === level)}
        />
      )}
    />
  );
}
