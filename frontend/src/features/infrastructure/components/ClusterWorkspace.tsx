import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Input } from '@/app/components/ui/input';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/app/components/ui/select';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { ToggleGroup, ToggleGroupItem } from '@/app/components/ui/toggle-group';
import { EmptyState } from '@/components/data-display';
import { StatusBadge } from '@/components/status/StatusBadge';
import { ContextBar } from '@/components/layout/ContextBar';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';
import { GitBranch, Network, ZoomIn, ZoomOut } from '@/components/icons';
import { ActionIcon } from '@/components/controls/ActionIcon';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { ClusterObjectInspector } from './ClusterObjectInspector';
import { StorageWorkspace } from './StorageWorkspace';
import { StorageDependencies } from './StorageDependencies';
import { ClusterSnapshots } from './ClusterSnapshots';
import { stateLabel } from '../logic/labels';

export function ClusterWorkspace({
  model,
  onImport,
  topologyCanvas,
}: {
  model: ClusterWorkspaceModel;
  onImport: () => void;
  topologyCanvas?: ReactNode;
}) {
  const { t } = useTranslation();
  if (!model.hasCase) return <EmptyState>{t('infrastructure.noCase')}</EmptyState>;
  return (
    <WorkspaceFrame>
      <WorkspaceCard className="flex min-h-0 flex-1 flex-col">
        <ContextBar align="end" className="h-auto min-h-9 flex-wrap border-b border-forensics-divider py-1.5">
          <ToggleGroup type="single" size="sm" value={model.panel} onValueChange={model.selectPanel}>
            <ToggleGroupItem value="graph">{t('clusterSnapshots.graph')}</ToggleGroupItem>
            <ToggleGroupItem value="storage">{t('storageWorkspace.title')}</ToggleGroupItem>
            <ToggleGroupItem value="dependencies">{t('storageTrace.title')}</ToggleGroupItem>
            <ToggleGroupItem value="snapshots">{t('clusterSnapshots.title')}</ToggleGroupItem>
          </ToggleGroup>
          {model.panel === 'graph' && model.sets.length ? (
            <Select value={model.selectedSetId ?? 'all'} onValueChange={model.selectSet}>
              <SelectTrigger className="mr-auto w-56" aria-label={t('clusterWorkspace.evidenceSet')}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('clusterWorkspace.allSources')}</SelectItem>
                {model.sets.map((item) => (
                  <SelectItem key={item.importSetId} value={item.importSetId}>
                    {item.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          ) : null}
          <Button shape="pill" size="xs" variant="solid" onClick={onImport}>
            <ActionIcon name="upload" />
            {t('importDataSource.openButton')}
          </Button>
          <Button shape="pill" size="xs" variant="solid" onClick={model.refresh}>
            <ActionIcon name="refresh" />
            {t('common.refresh')}
          </Button>
          <Button shape="pill" size="xs" variant="solid" onClick={model.openTimeline}>
            <ActionIcon name="history" />
            {t('clusterWorkspace.timeline')}
          </Button>
        </ContextBar>
        {model.panel === 'storage' && <StorageWorkspace model={model.storage} />}
        {model.panel === 'dependencies' && <StorageDependencies model={model.trace} />}
        {model.panel === 'snapshots' && <ClusterSnapshots model={model.snapshots} />}
        {model.panel === 'graph' && model.error ? (
          <StatusNotice tone="error" role="alert" className="py-2 text-xs">
            {model.error}
          </StatusNotice>
        ) : null}
        <div className={model.panel === 'graph' ? 'flex min-h-0 flex-1' : 'hidden'}>
          <aside className="flex w-56 shrink-0 flex-col border-r border-forensics-divider">
            <div className="border-b border-forensics-divider p-3">
              <div className="text-xs text-forensics-text">
                {t('clusterWorkspace.sources', { count: model.sourceRows.length })}
              </div>
              <div className="mt-1 text-[10px] text-forensics-muted">
                {model.summary ? stateLabel(model.summary.capabilityLevel, t) : null}
              </div>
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
            {model.summary?.manifestDigest ? (
              <div className="border-t border-forensics-divider p-3 text-[10px] text-forensics-muted break-all">
                {t('clusterWorkspace.manifest')}
                <div className="mt-1 font-mono">{model.summary.manifestDigest}</div>
              </div>
            ) : null}
          </aside>
          <section className="flex min-h-0 min-w-0 flex-1 flex-col">
            <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-forensics-divider p-2">
              <Button
                size="xs"
                shape="pill"
                variant="solid"
                aria-pressed={model.view === 'structure'}
                className={model.view === 'structure' ? undefined : 'opacity-55 hover:opacity-90'}
                onClick={() => model.setView('structure')}
              >
                <GitBranch size={12} />
                {t('clusterWorkspace.views.structure')}
              </Button>
              <Button
                size="xs"
                shape="pill"
                variant="solid"
                aria-pressed={model.view === 'network'}
                className={model.view === 'network' ? undefined : 'opacity-55 hover:opacity-90'}
                onClick={() => model.setView('network')}
              >
                <Network size={12} />
                {t('clusterWorkspace.views.network')}
              </Button>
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
                  {['all', 'proven', 'observed', 'candidate', 'conflict', 'missing'].map((state) => (
                    <SelectItem key={state} value={state}>
                      {state === 'all' ? t('clusterWorkspace.allStates') : stateLabel(state, t)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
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
            </div>
            <div className="min-h-0 flex-1 overflow-auto">
              {model.loading ? (
                <EmptyState>{t('common.loading')}</EmptyState>
              ) : model.panel !== 'graph' ? null : model.nodes.length ? (
                topologyCanvas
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
              {['proven', 'observed', 'candidate', 'conflict', 'missing'].map((state) => (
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
      </WorkspaceCard>
    </WorkspaceFrame>
  );
}
