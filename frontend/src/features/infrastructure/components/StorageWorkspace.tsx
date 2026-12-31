import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Checkbox } from '@/app/components/ui/checkbox';
import { Label } from '@/app/components/ui/label';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { EmptyState } from '@/components/data-display';
import { StatusBadge } from '@/components/status/StatusBadge';
import { StructureRunStatusView } from '@/features/structure-runs';
import { kindLabel, stateLabel } from '../logic/labels';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { StorageVersionDetails } from './StorageVersionDetails';
import { StorageInputSelector } from './StorageInputSelector';

export function StorageWorkspace({ model }: { model: ClusterWorkspaceModel['storage'] }) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-0 flex-1 text-xs">
      <StorageInputSelector model={model} />
      <ScrollArea className="min-w-0 flex-1">
        <div className="space-y-3 p-4">
          <div className="flex items-center justify-between">
            <h2 className="font-medium">{t('storageWorkspace.title')}</h2>
            {model.versionFilter && (
              <Button shape="pill" size="xs" variant="forensicsGhost" onClick={model.clearFilter}>
                {t('storageWorkspace.allVersions')}
              </Button>
            )}
            <Label className="text-xs">
              <Checkbox checked={model.history} onCheckedChange={(value) => model.setHistory(value === true)} />
              {t('storageWorkspace.history')}
            </Label>
          </div>
          {model.error && (
            <StatusNotice tone="error" role="alert">
              {model.error}
            </StatusNotice>
          )}
          {model.run && (
            <StructureRunStatusView model={model.run} expanded={model.expanded} onExpandedChange={model.setExpanded} />
          )}
          {model.objects.map((item) => (
            <Button
              key={item.versionId}
              shape="row"
              variant="forensicsGhost"
              className="h-auto w-full justify-between gap-3 px-3 py-2"
              aria-pressed={model.current?.versionId === item.versionId}
              onClick={() => model.select(item.versionId)}
            >
              <span className="min-w-0 text-left">
                <span className="block">{kindLabel(item.kind, t)}</span>
                <span className="block truncate font-mono text-[10px] text-forensics-muted">{item.nativeId}</span>
                {!item.current && <span>{t('storageWorkspace.historical')}</span>}
                {item.current && item.historyCount > 0n && (
                  <span>{t('storageWorkspace.historyCount', { total: item.historyCount.toString() })}</span>
                )}
              </span>
              <StatusBadge
                label={stateLabel(item.state, t)}
                variant="outline"
                tone={item.state === 'conflict' ? 'error' : item.state === 'published' ? 'success' : 'neutral'}
              />
            </Button>
          ))}
          {!model.objects.length && (
            <EmptyState>{t(model.loading ? 'common.loading' : 'storageWorkspace.empty')}</EmptyState>
          )}
          {model.hasMore && (
            <Button
              shape="pill"
              size="xs"
              variant="forensicsGhost"
              disabled={model.fetchingMore}
              onClick={model.loadMore}
            >
              {t('storageWorkspace.more')}
            </Button>
          )}
        </div>
      </ScrollArea>
      <ScrollArea className="w-80 shrink-0 border-l border-forensics-divider">
        {model.publish && (
          <Button
            shape="pill"
            variant="solid"
            size="sm"
            className="m-3"
            disabled={model.running}
            onClick={model.publish}
          >
            {t('storageWorkspace.publish')}
          </Button>
        )}
        {model.current ? (
          <StorageVersionDetails
            item={model.current}
            protection={model.protection}
            names={model.names}
            traceSource={model.traceSource}
            available={model.available}
          />
        ) : (
          <EmptyState>{t('storageWorkspace.select')}</EmptyState>
        )}
      </ScrollArea>
    </div>
  );
}
