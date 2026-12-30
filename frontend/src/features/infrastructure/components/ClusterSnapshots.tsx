import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Checkbox } from '@/app/components/ui/checkbox';
import { Input } from '@/app/components/ui/input';
import { Textarea } from '@/app/components/ui/textarea';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { EmptyState, KeyValueField } from '@/components/data-display';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { kindLabel, stateLabel } from '../logic/labels';

export function ClusterSnapshots({ model }: { model: ClusterWorkspaceModel['snapshots'] }) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-0 flex-1 text-xs">
      <ScrollArea className="w-64 shrink-0 border-r border-forensics-divider">
        <label className="flex items-center gap-2 p-3">
          <Checkbox checked={model.history} onCheckedChange={(value) => model.setHistory(value === true)} />
          {t('storageWorkspace.history')}
        </label>
        {model.rows.map((row) => (
          <Button
            key={row.id}
            shape="row"
            variant="forensicsGhost"
            className="h-auto w-full justify-start px-3 py-2 text-left"
            aria-pressed={row.id === model.current?.id}
            onClick={() => model.selectSnapshot(row.id)}
          >
            <span className="min-w-0">
              <span className="block truncate">{row.name}</span>
              <span className="text-[10px] text-forensics-muted">
                {t(row.current ? 'clusterSnapshots.current' : 'clusterSnapshots.history', {
                  id: row.sequence.toString(),
                  count: row.members.length,
                })}
              </span>
              {row.current && row.historyCount > 0n && (
                <span className="block">
                  {t('storageWorkspace.historyCount', { total: row.historyCount.toString() })}
                </span>
              )}
              {row.reviewCount > 0 && (
                <span className="block">{t('clusterSnapshots.pending', { count: row.reviewCount })}</span>
              )}
            </span>
          </Button>
        ))}
        {model.hasMore && (
          <Button variant="forensicsGhost" size="xs" onClick={model.loadMore}>
            {t('storageWorkspace.more')}
          </Button>
        )}
      </ScrollArea>
      <ScrollArea className="min-w-0 flex-1">
        <div className="space-y-3 p-4">
          {model.error && (
            <StatusNotice tone="error" role="alert">
              {model.error}
            </StatusNotice>
          )}
          {model.current ? (
            <>
              <h2 className="font-medium">{kindLabel(model.current.kind, t)}</h2>
              <div className="break-all font-mono text-[10px]">{model.current.id}</div>
              {model.current.members.map((item) => (
                <Button
                  key={`${item.sourceId}:${item.role}`}
                  shape="row"
                  variant="forensicsGhost"
                  className="h-auto w-full justify-between gap-2 text-left"
                  aria-pressed={model.member === item}
                  onClick={() => model.selectMember(item)}
                >
                  <span className="truncate">{model.names.get(item.sourceId) ?? item.sourceId}</span>
                  <span>{stateLabel(item.confidence, t)}</span>
                </Button>
              ))}
              {model.current.judgments.map((event) => (
                <section className="space-y-1 border-t border-forensics-divider pt-3" key={String(event.sequence)}>
                  <h3 className="font-medium">{t(`clusterSnapshots.${event.reviewState}`)}</h3>
                  <div>{model.names.get(event.judgment!.sourceId) ?? event.judgment!.sourceId}</div>
                  <div>{t(`clusterSnapshots.roles.${event.judgment!.role}`)}</div>
                  <div>
                    {t(`clusterSnapshots.${event.judgment!.decision}`)} · {event.judgment!.actor} · {event.recordedAt}
                  </div>
                  <div className="whitespace-pre-wrap break-words">{event.judgment!.reason}</div>
                  <div className="break-all font-mono text-[10px]">{event.judgment!.snapshotId}</div>
                </section>
              ))}
            </>
          ) : (
            <EmptyState>{t(model.loading ? 'common.loading' : 'clusterSnapshots.select')}</EmptyState>
          )}
        </div>
      </ScrollArea>
      {model.member && (
        <ScrollArea className="w-80 shrink-0 border-l border-forensics-divider">
          <div className="space-y-3 break-all p-4">
            <h3>{model.names.get(model.member.sourceId) ?? model.member.sourceId}</h3>
            <KeyValueField
              label={t('clusterSnapshots.role')}
              value={t(`clusterSnapshots.roles.${model.member.role}`)}
            />
            <KeyValueField label={t('storageWorkspace.revision')} value={model.member.revision.toString()} />
            <KeyValueField label={t('clusterWorkspace.evidence')} value={model.member.evidenceId} />
            {model.current?.current && (
              <>
                <Input
                  aria-label={t('clusterSnapshots.actor')}
                  placeholder={t('clusterSnapshots.actor')}
                  value={model.actor}
                  maxLength={256}
                  onChange={(event) => model.setActor(event.target.value)}
                />
                <Textarea
                  aria-label={t('clusterSnapshots.reason')}
                  placeholder={t('clusterSnapshots.reason')}
                  value={model.reason}
                  maxLength={4096}
                  onChange={(event) => model.setReason(event.target.value)}
                />
                <div className="flex flex-wrap gap-2">
                  {(['confirm', 'reject', 'revoke'] as const).map((decision) => (
                    <Button
                      key={decision}
                      variant="solid"
                      size="xs"
                      disabled={!model.canSubmit || (decision === 'revoke' && !model.canRevoke)}
                      onClick={() => model.submit(decision)}
                    >
                      {t(`clusterSnapshots.${decision}`)}
                    </Button>
                  ))}
                </div>
              </>
            )}
          </div>
        </ScrollArea>
      )}
    </div>
  );
}
