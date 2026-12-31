import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Checkbox } from '@/app/components/ui/checkbox';
import { Input } from '@/app/components/ui/input';
import { Label } from '@/app/components/ui/label';
import { Textarea } from '@/app/components/ui/textarea';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { EmptyState, KeyValueField } from '@/components/data-display';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { kindLabel, stateLabel } from '../logic/labels';
import { judgmentTime } from '../logic/judgments';

export function ClusterSnapshots({ model }: { model: ClusterWorkspaceModel['snapshots'] }) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-0 flex-1 text-xs">
      <ScrollArea className="w-64 shrink-0 border-r border-forensics-divider">
        <Label className="p-3 text-xs">
          <Checkbox checked={model.history} onCheckedChange={(value) => model.setHistory(value === true)} />
          {t('storageWorkspace.history')}
        </Label>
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
          <Button
            shape="pill"
            variant="forensicsGhost"
            size="xs"
            disabled={model.fetchingMore}
            onClick={model.loadMore}
          >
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
              {model.relations.map((item) => (
                <Button
                  key={JSON.stringify([item.sourceId, item.targetId, item.role])}
                  shape="row"
                  variant="forensicsGhost"
                  className="h-auto w-full justify-between gap-2 text-left"
                  aria-pressed={model.member === item}
                  onClick={() => model.selectMember(item)}
                >
                  <span className="min-w-0">
                    <span className="block truncate">{model.names.get(item.sourceId) ?? item.sourceLabel}</span>
                    <span className="block truncate text-forensics-muted">
                      {t(`clusterSnapshots.roles.${item.role}`)} · {model.names.get(item.targetId) ?? item.targetLabel}
                    </span>
                  </span>
                  <span>{stateLabel(item.confidence, t)}</span>
                </Button>
              ))}
              {model.moreRelations && (
                <Button shape="pill" variant="forensicsGhost" size="xs" onClick={model.showMore}>
                  {t('storageWorkspace.more')}
                </Button>
              )}
              {model.current.judgments.map((event) => (
                <section className="space-y-1 border-t border-forensics-divider pt-3" key={String(event.sequence)}>
                  <h3 className="font-medium">{t(`clusterSnapshots.${event.reviewState}`)}</h3>
                  <div>{model.names.get(event.judgment!.sourceId) ?? event.judgment!.sourceId}</div>
                  <div>{t(`clusterSnapshots.roles.${event.judgment!.role}`)}</div>
                  <div className="break-all">
                    {model.names.get(event.judgment!.targetId) ?? event.judgment!.targetId}
                  </div>
                  {event.judgment!.validFrom !== undefined && (
                    <KeyValueField label={t('clusterSnapshots.from')} value={judgmentTime(event.judgment!.validFrom)} />
                  )}
                  {event.judgment!.validUntil !== undefined && (
                    <KeyValueField
                      label={t('clusterSnapshots.until')}
                      value={judgmentTime(event.judgment!.validUntil)}
                    />
                  )}
                  <div>
                    {t(`clusterSnapshots.${event.judgment!.decision}`)} · {event.judgment!.actor} · {event.recordedAt}
                  </div>
                  <div className="whitespace-pre-wrap break-words">{event.judgment!.reason}</div>
                  <div className="break-all font-mono text-[10px]">{event.judgment!.snapshotId}</div>
                  {model.current?.current && event.judgment?.snapshotId !== model.current.id && (
                    <Button
                      shape="pill"
                      variant="forensicsOutline"
                      size="xs"
                      onClick={() => model.selectMember(event.judgment)}
                    >
                      {t('clusterSnapshots.review')}
                    </Button>
                  )}
                </section>
              ))}
            </>
          ) : (
            <EmptyState>{t(model.loading ? 'common.loading' : 'clusterSnapshots.select')}</EmptyState>
          )}
        </div>
      </ScrollArea>
      {model.selection && (model.member || model.canDismiss) && (
        <ScrollArea className="w-80 shrink-0 border-l border-forensics-divider">
          <div className="space-y-3 break-all p-4">
            <h3>
              {model.names.get(model.selection.sourceId) ?? model.member?.sourceLabel ?? model.selection.sourceId}
            </h3>
            <KeyValueField
              label={t('clusterSnapshots.role')}
              value={t(`clusterSnapshots.roles.${model.selection.role}`)}
            />
            <KeyValueField
              label={t('clusterSnapshots.endpoint')}
              value={model.member?.targetLabel ?? model.selection.targetId}
            />
            {model.member?.storageVersion && (
              <Button
                shape="pill"
                variant="forensicsOutline"
                size="xs"
                onClick={() => model.openStorage(model.member!.storageVersion!)}
              >
                {t('clusterSnapshots.openVersion')}
              </Button>
            )}
            {model.member?.evidence.map((proof, index) => (
              <section className="space-y-1 border-t border-forensics-divider pt-2" key={index}>
                <div>{model.names.get(proof.sourceId) ?? proof.sourceId}</div>
                <KeyValueField label={t('storageWorkspace.revision')} value={proof.revision.toString()} />
                <KeyValueField label={t('clusterWorkspace.evidence')} value={proof.assertionId} />
                {proof.fileId && <KeyValueField label={t('clusterSnapshots.file')} value={proof.fileId} />}
                {proof.version && <KeyValueField label={t('clusterSnapshots.version')} value={proof.version} />}
                {proof.observedAt !== undefined && (
                  <KeyValueField label={t('clusterSnapshots.observed')} value={judgmentTime(proof.observedAt)} />
                )}
              </section>
            ))}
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
                <Label className="block text-xs">
                  {t('clusterSnapshots.from')}
                  <Input
                    type="datetime-local"
                    step={1}
                    value={model.from}
                    onChange={(e) => model.setFrom(e.target.value)}
                  />
                </Label>
                <Label className="block text-xs">
                  {t('clusterSnapshots.until')}
                  <Input
                    type="datetime-local"
                    step={1}
                    value={model.until}
                    onChange={(e) => model.setUntil(e.target.value)}
                  />
                </Label>
                {model.invalidPeriod && <StatusNotice tone="error">{t('clusterSnapshots.invalidPeriod')}</StatusNotice>}
                {model.stale && <StatusNotice tone="error">{t('clusterSnapshots.stale')}</StatusNotice>}
                <div className="flex flex-wrap gap-2">
                  {model.member &&
                    (['confirm', 'reject', 'revoke'] as const).map((decision) => (
                      <Button
                        key={decision}
                        shape="pill"
                        variant="solid"
                        size="xs"
                        disabled={!model.canSubmit || (decision === 'revoke' && !model.canRevoke)}
                        onClick={() => model.submit(decision)}
                      >
                        {t(`clusterSnapshots.${decision}`)}
                      </Button>
                    ))}
                  {model.canDismiss && (
                    <Button
                      shape="pill"
                      variant="forensicsOutline"
                      size="xs"
                      disabled={!model.canSubmit}
                      onClick={() => model.submit('dismiss')}
                    >
                      {t('clusterSnapshots.dismiss')}
                    </Button>
                  )}
                </div>
              </>
            )}
          </div>
        </ScrollArea>
      )}
    </div>
  );
}
