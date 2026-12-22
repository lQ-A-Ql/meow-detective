import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Input } from '@/app/components/ui/input';
import { ResizableGroup, ResizablePanel, ResizableHandle } from '@/app/components/ui/resizable';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { ContextBar } from '@/components/layout/ContextBar';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { LogDetailsView } from './LogDetailsView';
import type { LogWorkspaceModel } from '../use-log-workspace-model';
import type { ApplicationLogLevel, ApplicationLogFilter } from '@/types/applicationLog';

export function LogWorkspaceView({
  model,
  renderPanel,
}: {
  model: LogWorkspaceModel;
  renderPanel: (level: ApplicationLogLevel) => ReactNode;
}) {
  const { t } = useTranslation();
  const fields: Array<keyof ApplicationLogFilter> = ['text', 'target', 'caseId', 'dataSourceId', 'jobId'];
  return (
    <WorkspaceFrame>
      <WorkspaceCard className="log-workspace" aria-label={t('logs.title')}>
        <ContextBar className="log-toolbar h-auto min-h-9 flex-wrap py-1.5">
          <div className="log-filters">
            {fields.map((field) => (
              <Input
                key={field}
                value={model.filter[field]}
                aria-label={t(`logs.filters.${field}`)}
                placeholder={t(`logs.filters.${field}`)}
                maxLength={256}
                onChange={(event) => model.setFilter((current) => ({ ...current, [field]: event.target.value }))}
              />
            ))}
          </div>
          <Button shape="pill" variant="forensicsSurface" onClick={() => model.setPaused(!model.paused)}>
            <ActionIcon name={model.paused ? 'play' : 'pause'} />
            {t(model.paused ? 'logs.resume' : 'logs.pause')}
          </Button>
          <Button shape="pill" variant="forensicsGhost" onClick={model.clearDisplay}>
            <ActionIcon name="erase" />
            {t('logs.clear')}
          </Button>
          <Button shape="pill" variant="forensicsGhost" disabled={model.busy} onClick={model.loadHistory}>
            <ActionIcon name="history" />
            {t('logs.history')}
          </Button>
        </ContextBar>
        {model.error ? (
          <StatusNotice tone="error" role="alert" className="log-failure border-0">
            {model.error}
          </StatusNotice>
        ) : null}
        {model.buffer.latest?.writer.failure ? (
          <StatusNotice tone="error" role="alert" className="log-failure border-0">
            <span>
              {t('logs.writerFailed')} {model.buffer.latest.writer.failure}
            </span>
            <Button shape="pill" variant="forensicsSurface" disabled={model.busy} onClick={model.reopenWriter}>
              {t('logs.retry')}
            </Button>
          </StatusNotice>
        ) : null}
        {model.buffer.latest?.writer.failedRecords ? (
          <StatusNotice tone="warning" role="status" className="log-failure border-0">
            {t('logs.failedRecords', { records: model.buffer.latest.writer.failedRecords.toString() })}
          </StatusNotice>
        ) : null}
        <div className="log-panels">
          <ResizableGroup direction="horizontal" autoSaveId="application-log-columns">
            <ResizablePanel defaultSize={56} minSize={30}>
              {renderPanel('info')}
            </ResizablePanel>
            <ResizableHandle aria-label={t('logs.resizeColumns')} />
            <ResizablePanel defaultSize={44} minSize={25}>
              <ResizableGroup direction="vertical" autoSaveId="application-log-rows">
                <ResizablePanel defaultSize={50} minSize={20}>
                  {renderPanel('warning')}
                </ResizablePanel>
                <ResizableHandle aria-label={t('logs.resizeRows')} />
                <ResizablePanel defaultSize={50} minSize={20}>
                  {renderPanel('error')}
                </ResizablePanel>
              </ResizableGroup>
            </ResizablePanel>
          </ResizableGroup>
        </div>
        <LogDetailsView model={model} />
      </WorkspaceCard>
    </WorkspaceFrame>
  );
}
