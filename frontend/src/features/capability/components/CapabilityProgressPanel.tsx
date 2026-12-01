import { CircleAlert, LoaderCircle } from '@/components/icons';
import { Button } from '@/app/components/ui/button';
import { Progress } from '@/app/components/ui/progress';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { dataSourceParentLabel } from '@/lib/data-source-utils';
import type { DataSourceSummary, SourceCapability } from '@/types/models';
import { useTranslation } from 'react-i18next';

export function CapabilityProgressPanel({
  rows,
  sources,
  pendingSourceId,
  actionsDisabled = false,
  action = 'retry',
  onAction,
  errors,
  testId,
}: {
  rows: SourceCapability[];
  sources: DataSourceSummary[];
  pendingSourceId?: string;
  actionsDisabled?: boolean;
  action?: 'retry' | 'rebuild';
  onAction?: (dataSourceId: string) => void;
  errors?: ReadonlyMap<string, string>;
  testId?: string;
}) {
  const { t } = useTranslation();
  if (!rows.length) return null;
  const byId = new Map(sources.map((source) => [source.id, source]));
  return (
    <div className="space-y-2" data-testid={testId}>
      {rows.map((row) => {
        const source = byId.get(row.dataSourceId);
        const parentLabel = source ? dataSourceParentLabel(source) : undefined;
        const active = row.state === 'running' || row.state === 'queued';
        const failed = row.state === 'failed';
        const pending = pendingSourceId === row.dataSourceId;
        const total = row.progress?.total ?? 0;
        const done = row.progress?.done ?? 0;
        const determinate = total > 0;
        const value = determinate ? Math.min(100, Math.round((done / total) * 100)) : undefined;
        const tone = failed ? 'error' : active || row.state === 'deferred' ? 'warning' : 'neutral';
        return (
          <StatusNotice
            key={`${row.dataSourceId}:${row.capability}`}
            tone={tone}
            className="py-2"
            data-testid={`capability-progress-${row.capability}-${row.dataSourceId}`}
          >
            <div className="flex min-w-0 items-start gap-2">
              {active ? (
                <LoaderCircle size={13} className="mt-0.5 shrink-0 animate-spin" />
              ) : (
                <CircleAlert size={13} className="mt-0.5 shrink-0" />
              )}
              <div className="min-w-0 flex-1 space-y-1.5">
                <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="min-w-0 truncate font-medium text-forensics-text">
                    {source?.name ?? row.dataSourceId}
                  </span>
                  <span className="text-[10px] text-forensics-muted">
                    {t(`capabilityProgress.states.${row.state}`)}
                  </span>
                  {row.progress?.phase ? (
                    <span className="font-mono text-[10px] text-forensics-muted-light">
                      {t(`capabilityProgress.phases.${row.progress.phase}`, {
                        defaultValue: row.progress.phase,
                      })}
                    </span>
                  ) : null}
                </div>
                {parentLabel ? (
                  <div className="truncate text-[10px] text-forensics-muted" title={parentLabel}>
                    {t('capabilityProgress.derivedFrom', { parents: parentLabel })}
                  </div>
                ) : null}
                <Progress
                  value={value}
                  indeterminate={!determinate}
                  aria-label={t(`capabilityProgress.labels.${row.capability}`)}
                  aria-valuetext={
                    determinate
                      ? t('capabilityProgress.count', { done, total })
                      : t('capabilityProgress.processed', { done })
                  }
                />
                <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 font-mono text-[10px]">
                  <span>
                    {determinate
                      ? t('capabilityProgress.count', { done, total })
                      : t('capabilityProgress.processed', { done })}
                  </span>
                  {onAction && !active ? (
                    <Button
                      type="button"
                      shape="pill"
                      variant="forensicsOutline"
                      size="xs"
                      disabled={actionsDisabled || pending}
                      onClick={() => onAction(row.dataSourceId)}
                    >
                      {pending ? <LoaderCircle size={11} className="animate-spin" /> : null}
                      {t(`capabilityProgress.actions.${action}`)}
                    </Button>
                  ) : null}
                </div>
                {row.errorCode || row.detail || errors?.get(row.dataSourceId) ? (
                  <div className="break-words text-[10px] text-forensics-muted">
                    {errors?.get(row.dataSourceId) ?? row.errorCode ?? row.detail}
                  </div>
                ) : null}
              </div>
            </div>
          </StatusNotice>
        );
      })}
    </div>
  );
}
