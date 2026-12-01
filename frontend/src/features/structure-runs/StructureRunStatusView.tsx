import { useTranslation } from 'react-i18next';
import { Badge } from '@/app/components/ui/badge';
import { Button } from '@/app/components/ui/button';
import { Disclosure } from '@/app/components/ui/disclosure';
import { Progress } from '@/app/components/ui/progress';
import type { useStructureRunStatus } from './use-structure-run-status';

interface Props {
  model: ReturnType<typeof useStructureRunStatus>;
  expanded: boolean;
  onExpandedChange: (value: boolean) => void;
}

export function StructureRunStatusView({ model, expanded, onExpandedChange }: Props) {
  const { t } = useTranslation();
  const summary = model.summary;
  const active = summary?.state === 'queued' || summary?.state === 'running';
  return (
    <div className="mt-2 min-w-0 space-y-2 text-[11px]" aria-live="polite">
      {summary ? (
        <>
          <Badge variant="secondary">{t(`structureRun.states.${summary.state}`)}</Badge>
          <div className="text-forensics-text-secondary">
            {t('structureRun.counts', { targets: summary.targetCount, activities: summary.activityCount })}
          </div>
        </>
      ) : null}
      {active || model.loading ? <Progress value={null} indeterminate aria-label={t('structureRun.loading')} /> : null}
      {model.errorText ? <div role="alert">{model.errorText}</div> : null}
      <div className="flex gap-2">
        {active ? (
          <Button shape="pill" variant="ghost" disabled={model.actions.pending} onClick={model.actions.cancel}>
            {t('common.cancel')}
          </Button>
        ) : null}
        {summary && ['partial', 'failed', 'cancelled', 'interrupted'].includes(summary.state) ? (
          <Button shape="pill" variant="ghost" disabled={model.actions.pending} onClick={model.actions.retry}>
            {t('common.retry')}
          </Button>
        ) : null}
      </div>
      <Disclosure
        open={expanded}
        onToggle={(event) => onExpandedChange(event.currentTarget.open)}
        summary={t('structureRun.details')}
      >
        <div className="space-y-2">
          <div>{t('structureRun.targets')}</div>
          {model.targets.map((target, index) => (
            <div key={target.targetId} className="flex min-w-0 justify-between gap-3">
              <span title={target.targetId}>{t('structureRun.target', { number: index + 1 })}</span>
              <span>{t(`structureRun.outcomes.${target.status}`)}</span>
              {!active && target.status !== 'verified' && summary?.state !== 'succeeded' ? (
                <Button
                  shape="pill"
                  variant="ghost"
                  disabled={model.actions.pending}
                  onClick={() => model.actions.retryTarget(target.targetId)}
                >
                  {t('common.retry')}
                </Button>
              ) : null}
            </div>
          ))}
          {model.moreTargets ? (
            <Button shape="pill" variant="ghost" onClick={model.loadTargets} disabled={model.loadingTargets}>
              {t('structureRun.moreTargets')}
            </Button>
          ) : null}
          <div>{t('structureRun.activities')}</div>
          {model.activities.map((activity, index) => (
            <div key={activity.workKey} className="flex min-w-0 justify-between gap-3">
              <span title={activity.workKey}>{t('structureRun.activity', { number: index + 1 })}</span>
              <span>{t(`structureRun.activityStates.${activity.state}`)}</span>
            </div>
          ))}
          {model.moreActivities ? (
            <Button shape="pill" variant="ghost" onClick={model.loadActivities} disabled={model.loadingActivities}>
              {t('structureRun.moreActivities')}
            </Button>
          ) : null}
        </div>
      </Disclosure>
    </div>
  );
}
