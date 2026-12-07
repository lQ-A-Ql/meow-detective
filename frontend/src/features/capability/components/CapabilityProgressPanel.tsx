import { CircleAlert, LoaderCircle } from '@/components/icons';
import { Button } from '@/app/components/ui/button';
import { Progress } from '@/app/components/ui/progress';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { dataSourceParentLabel } from '@/lib/data-source-utils';
import { CapabilityState, type DataSourceSummary, type SourceCapability } from '@/types/models';
import { CAPABILITY_NAMES, CAPABILITY_STATE_NAMES } from '../capability-labels';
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
        const active = row.state === CapabilityState.RUNNING || row.state === CapabilityState.QUEUED;
        const failed = row.state === CapabilityState.FAILED;
        const pending = pendingSourceId === row.dataSourceId;
        const total = row.progress?.total ?? 0n;
        const done = row.progress?.done ?? 0n;
        const determinate = total > 0n;
        const ratio = determinate ? (done * 100n + total / 2n) / total : 0n;
        const value = determinate ? Number(ratio > 100n ? 100n : ratio) : undefined;
        const tone = failed ? 'error' : active || row.state === CapabilityState.DEFERRED ? 'warning' : 'neutral';
        return (
          <StatusNotice
            key={`${row.dataSourceId}:${row.capability}`}
            tone={tone}
            className="py-2"
            data-testid={`capability-progress-${CAPABILITY_NAMES[row.capability]}-${row.dataSourceId}`}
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
                    {t(`capabilityProgress.states.${CAPABILITY_STATE_NAMES[row.state]}`)}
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
                  aria-label={t(`capabilityProgress.labels.${CAPABILITY_NAMES[row.capability]}`)}
                  aria-valuetext={
                    determinate
                      ? t('capabilityProgress.count', { done: done.toString(), total: total.toString() })
                      : t('capabilityProgress.processed', { done: done.toString() })
                  }
                />
                <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 font-mono text-[10px]">
                  <span>
                    {determinate
                      ? t('capabilityProgress.count', { done: done.toString(), total: total.toString() })
                      : t('capabilityProgress.processed', { done: done.toString() })}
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
