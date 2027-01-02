import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Input } from '@/app/components/ui/input';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/app/components/ui/select';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { Tooltip } from '@/app/components/ui/tooltip';
import { EmptyState } from '@/components/data-display';
import { StatusBadge } from '@/components/status/StatusBadge';
import { GitBranch, Network, ZoomIn, ZoomOut } from '@/components/icons';
import { ActionIcon } from '@/components/controls/ActionIcon';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { stateLabel } from '../logic/labels';
import { ClusterObjectInspector } from './ClusterObjectInspector';

const states = ['proven', 'observed', 'candidate', 'conflict', 'missing'];
const views = [
  { id: 'structure', Icon: GitBranch },
  { id: 'network', Icon: Network },
] as const;

export function ClusterGraphPanel({
  model,
  onImport,
  children,
}: {
  model: ClusterWorkspaceModel;
  onImport: () => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <>
      {model.error && (
        <StatusNotice tone="error" role="alert" className="py-2 text-xs">
          {model.error}
        </StatusNotice>
      )}
      <div className="flex min-h-0 flex-1">
        <aside className="flex w-56 shrink-0 flex-col border-r border-forensics-divider">
          <div className="border-b border-forensics-divider p-3">
            <div className="text-xs text-forensics-text">
              {t('clusterWorkspace.sources', { count: model.sourceRows.length })}
            </div>
            {model.summary && (
              <div className="mt-1 text-[10px] text-forensics-muted">
                {stateLabel(model.summary.capabilityLevel, t)}
              </div>
            )}
          </div>
          <ScrollArea className="min-h-0 flex-1">
            {model.sourceRows.map((source) => (
              <Button
                key={source.id}
                shape="row"
                variant="forensicsGhost"
                className="h-auto w-full justify-start gap-2 px-3 py-2 text-left"
                aria-pressed={source.selected}
                onClick={() => model.selectSource(source.id)}
              >
                <ActionIcon name="list" />
                <span className="min-w-0">
                  <span className="block truncate text-[11px]" title={source.name}>
                    {source.name}
                  </span>
                  <span className="mt-0.5 block truncate font-mono text-[9px] text-forensics-muted">
                    {source.kindLabel}
                  </span>
                </span>
              </Button>
            ))}
          </ScrollArea>
          {model.summary?.manifestDigest && (
            <div className="border-t border-forensics-divider p-3 text-[10px] text-forensics-muted break-all">
              {t('clusterWorkspace.manifest')}
              <div className="mt-1 font-mono">{model.summary.manifestDigest}</div>
            </div>
          )}
        </aside>
        <section className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-forensics-divider p-2">
            {views.map(({ id, Icon }) => (
              <Button
                key={id}
                size="xs"
                shape="pill"
                variant="solid"
                aria-pressed={model.view === id}
                className={model.view === id ? undefined : 'opacity-55 hover:opacity-90'}
                onClick={() => model.setView(id)}
              >
                <Icon size={12} />
                {t(`clusterWorkspace.views.${id}`)}
              </Button>
            ))}
            <Input
              value={model.query}
              onChange={(event) => model.setQuery(event.target.value)}
              className="ml-auto w-44"
              aria-label={t('clusterWorkspace.search')}
              placeholder={t('clusterWorkspace.search')}
            />
            <Select
              value={model.status || 'all'}
              onValueChange={(value) => model.setStatus(value === 'all' ? '' : value)}
            >
              <SelectTrigger className="w-32" aria-label={t('clusterWorkspace.status')}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('clusterWorkspace.allStates')}</SelectItem>
                {states.map((state) => (
                  <SelectItem key={state} value={state}>
                    {stateLabel(state, t)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <Button
              size="xs"
              shape="pill"
              variant="solid"
              aria-pressed={model.showDetails}
              className={model.showDetails ? undefined : 'opacity-75 hover:opacity-100'}
              onClick={model.toggleShowDetails}
            >
              <ActionIcon name={model.showDetails ? 'eye' : 'eye-off'} />
              {model.showDetails
                ? t('clusterWorkspace.hideDetails')
                : model.hiddenDetailCount > 0
                  ? t('clusterWorkspace.detailsToggleCount', { count: model.hiddenDetailCount })
                  : t('clusterWorkspace.detailsToggle')}
            </Button>
            <Button
              size="iconSm"
              variant="forensicsGhost"
              onClick={model.zoomOut}
              aria-label={t('graph.controls.zoomOut')}
            >
              <ZoomOut size={12} />
            </Button>
            <Button shape="pill" size="xs" variant="solid" onClick={model.resetZoom}>
              {Math.round(model.zoom * 100)}%
            </Button>
            <Button
              size="iconSm"
              variant="forensicsGhost"
              onClick={model.zoomIn}
              aria-label={t('graph.controls.zoomIn')}
            >
              <ZoomIn size={12} />
            </Button>
            <Tooltip content={t('graph.controls.fit')}>
              <Button
                size="iconSm"
                variant="forensicsGhost"
                onClick={model.fitView}
                aria-label={t('graph.controls.fit')}
              >
                <ActionIcon name="fit" />
              </Button>
            </Tooltip>
          </div>
          <div className="relative min-h-0 flex-1 overflow-hidden">
            {model.loading ? (
              <EmptyState>{t('common.loading')}</EmptyState>
            ) : model.nodes.length ? (
              children
            ) : (
              <EmptyState
                title={t('clusterWorkspace.empty')}
                action={
                  <Button shape="pill" variant="solid" onClick={onImport}>
                    {t('importDataSource.openButton')}
                  </Button>
                }
              />
            )}
          </div>
          <footer className="flex shrink-0 flex-wrap items-center gap-3 border-t border-forensics-divider px-3 py-2 text-[10px] text-forensics-muted">
            <span>{t('clusterWorkspace.graphCount', { nodes: model.nodes.length, edges: model.edges.length })}</span>
            {states.map((state) => (
              <StatusBadge
                key={state}
                label={stateLabel(state, t)}
                variant="outline"
                tone={state === 'proven' ? 'success' : state === 'conflict' ? 'error' : 'neutral'}
              />
            ))}
          </footer>
        </section>
        <ClusterObjectInspector model={model} />
      </div>
    </>
  );
}
