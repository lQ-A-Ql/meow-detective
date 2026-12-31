import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/app/components/ui/select';
import { ToggleGroup, ToggleGroupItem } from '@/app/components/ui/toggle-group';
import { EmptyState } from '@/components/data-display';
import { ContextBar } from '@/components/layout/ContextBar';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';
import { ActionIcon } from '@/components/controls/ActionIcon';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { ClusterGraphPanel } from './ClusterGraphPanel';
import { StorageWorkspace } from './StorageWorkspace';
import { StorageDependencies } from './StorageDependencies';
import { ClusterSnapshots } from './ClusterSnapshots';

export function ClusterWorkspace({
  model,
  onImport,
  topologyCanvas,
}: {
  model: ClusterWorkspaceModel;
  onImport: () => void;
  topologyCanvas: ReactNode;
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
          {model.panel === 'graph' && model.batches.length ? (
            <Select value={model.selectedBatch ?? 'all'} onValueChange={model.selectBatch}>
              <SelectTrigger className="mr-auto w-56" aria-label={t('clusterWorkspace.evidenceSet')}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('clusterWorkspace.allSources')}</SelectItem>
                {model.batches.map((item) => (
                  <SelectItem key={item.batchId} value={item.batchId}>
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
        {model.panel === 'graph' && (
          <ClusterGraphPanel model={model} onImport={onImport}>
            {topologyCanvas}
          </ClusterGraphPanel>
        )}
        {model.panel === 'storage' && <StorageWorkspace model={model.storage} />}
        {model.panel === 'dependencies' && <StorageDependencies model={model.trace} />}
        {model.panel === 'snapshots' && <ClusterSnapshots model={model.snapshots} />}
      </WorkspaceCard>
    </WorkspaceFrame>
  );
}
