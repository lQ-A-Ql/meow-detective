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
        const attempt = row.activeAttempt;
        const state = attempt?.state ?? row.state;
        const progress = attempt ? attempt.progress : row.progress;
        const detail = errors?.get(row.dataSourceId) ?? (attempt ? attempt.detail : (row.errorCode ?? row.detail));
        const active = state === CapabilityState.RUNNING || state === CapabilityState.QUEUED;
        const failed = state === CapabilityState.FAILED;
        const resultStatus =
          row.state === CapabilityState.READY
            ? 'readable'
            : row.state === CapabilityState.PARTIAL
              ? 'partial'
              : row.state === CapabilityState.STALE
                ? 'stale'
                : 'unavailable';
        const pending = pendingSourceId === row.dataSourceId;
        const total = progress?.total ?? 0n;
        const done = progress?.done ?? 0n;
        const determinate = total > 0n;
        const ratio = determinate ? (done * 100n + total / 2n) / total : 0n;
        const value = determinate ? Number(ratio > 100n ? 100n : ratio) : undefined;
        const showProgress = active || progress !== undefined;
        const tone = failed ? 'error' : active || state === CapabilityState.DEFERRED ? 'warning' : 'neutral';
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
                    {t(`capabilityProgress.states.${CAPABILITY_STATE_NAMES[state]}`)}
                  </span>
                  {attempt ? (
                    <span className="text-[10px] text-forensics-muted">
                      {t(`capabilityProgress.results.${resultStatus}`)}
                    </span>
                  ) : null}
                  {progress?.phase ? (
                    <span className="font-mono text-[10px] text-forensics-muted-light">
                      {t(`capabilityProgress.phases.${progress.phase}`, {
                        defaultValue: progress.phase,
                      })}
                    </span>
                  ) : null}
                </div>
                {parentLabel ? (
                  <div className="truncate text-[10px] text-forensics-muted" title={parentLabel}>
                    {t('capabilityProgress.derivedFrom', { parents: parentLabel })}
                  </div>
                ) : null}
                {showProgress ? (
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
                ) : null}
                <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 font-mono text-[10px]">
                  {showProgress ? (
                    <span>
                      {determinate
                        ? t('capabilityProgress.count', { done: done.toString(), total: total.toString() })
                        : t('capabilityProgress.processed', { done: done.toString() })}
                    </span>
                  ) : null}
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
                {detail ? <div className="break-words text-[10px] text-forensics-muted">{detail}</div> : null}
              </div>
            </div>
          </StatusNotice>
        );
      })}
    </div>
  );
}
