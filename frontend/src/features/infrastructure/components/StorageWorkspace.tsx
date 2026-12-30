import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Checkbox } from '@/app/components/ui/checkbox';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { EmptyState } from '@/components/data-display';
import { StatusBadge } from '@/components/status/StatusBadge';
import { StructureRunStatusView } from '@/features/structure-runs';
import { kindLabel, stateLabel } from '../logic/labels';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { StorageVersionDetails } from './StorageVersionDetails';

export function StorageWorkspace({ model }: { model: ClusterWorkspaceModel['storage'] }) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-0 flex-1 text-xs">
      <aside className="flex w-64 shrink-0 flex-col border-r border-forensics-divider">
        <h2 className="p-3 font-medium">{t('storageWorkspace.inputs')}</h2>
        <ScrollArea className="min-h-0 flex-1">
          {model.rows.map((row) => (
            <label key={row.key} className="flex cursor-pointer items-center gap-2 px-3 py-2">
              <Checkbox
                checked={model.selection.has(row.key)}
                disabled={model.running}
                onCheckedChange={(value) => model.setChecked(row.key, value === true)}
              />
              <span className="min-w-0">
                <span className="block truncate" title={row.name}>
                  {row.name}
                </span>
                <span className="text-[10px] text-forensics-muted">{row.kind}</span>
              </span>
            </label>
          ))}
          {!model.rows.length && <EmptyState>{t('storageWorkspace.noInputs')}</EmptyState>}
        </ScrollArea>
        <Button
          className="m-3"
          variant="solid"
          size="sm"
          disabled={model.running || !model.selectedCount}
          onClick={model.discover}
        >
          {t('storageWorkspace.discover', { count: model.selectedCount })}
        </Button>
      </aside>
      <ScrollArea className="min-w-0 flex-1">
        <div className="space-y-3 p-4">
          <div className="flex items-center justify-between">
            <h2 className="font-medium">{t('storageWorkspace.title')}</h2>
            <label className="flex items-center gap-2">
              <Checkbox checked={model.history} onCheckedChange={(value) => model.setHistory(value === true)} />
              {t('storageWorkspace.history')}
            </label>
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
            <Button size="xs" variant="forensicsGhost" disabled={model.fetchingMore} onClick={model.loadMore}>
              {t('storageWorkspace.more')}
            </Button>
          )}
        </div>
      </ScrollArea>
      <ScrollArea className="w-80 shrink-0 border-l border-forensics-divider">
        {model.current ? (
          <StorageVersionDetails
            item={model.current}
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
