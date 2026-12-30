import { useTranslation } from 'react-i18next';
import { Badge } from '@/app/components/ui/badge';
import { Button } from '@/app/components/ui/button';
import { Disclosure } from '@/app/components/ui/disclosure';
import { Progress } from '@/app/components/ui/progress';
import { StatusNotice } from '@/app/components/ui/status-notice';
import type { useStructureRunStatus } from '../hooks/use-structure-run-status';
import { coverageSummaryModel } from '../coverage-summary';
import { StructureCoverageView } from './StructureCoverageView';
import { StructureGoalDiagnosticsView } from './StructureGoalDiagnosticsView';
import { StructureLineageView } from './StructureLineageView';

interface Props {
  model: ReturnType<typeof useStructureRunStatus>;
  expanded: boolean;
  onExpandedChange: (value: boolean) => void;
}

export function StructureRunStatusView({ model, expanded, onExpandedChange }: Props) {
  const { t } = useTranslation();
  const summary = model.summary;
  const discovery = summary?.discovery;
  const active = summary?.state === 'queued' || summary?.state === 'running';
  const recovery = summary?.recoveryFailure;
  const canRetryPublication = summary?.state === 'succeeded' && recovery?.stage === 'publication' && recovery.retryable;
  const canRetry =
    summary && (canRetryPublication || ['partial', 'failed', 'cancelled', 'interrupted'].includes(summary.state));
  return (
    <div className="mt-2 min-w-0 space-y-2 text-[11px]" aria-live="polite">
      {summary ? (
        <>
          <div className="flex items-center gap-2">
            <span>{t('structureRun.status')}</span>
            <Badge variant="secondary">{t(`structureRun.states.${summary.state}`)}</Badge>
          </div>
          <div className="text-forensics-text-secondary">
            {t('structureRun.counts', { targets: summary.targetCount, activities: summary.activityCount })}
          </div>
          {discovery && (
            <div className="text-forensics-text-secondary">
              {t('structureRun.discovery', {
                steps: discovery.steps.toString(),
                stepLimit: discovery.stepLimit.toString(),
                views: discovery.views.toString(),
                viewLimit: discovery.viewLimit.toString(),
                children: discovery.maxChildren.toString(),
                childLimit: discovery.childLimit.toString(),
              })}
            </div>
          )}
        </>
      ) : null}
      {active || model.loading ? <Progress value={null} indeterminate aria-label={t('structureRun.loading')} /> : null}
      {recovery ? (
        <StatusNotice tone="error" role="alert" className="border-0 bg-transparent p-0">
          {recovery.message}
        </StatusNotice>
      ) : null}
      {model.errorText ? (
        <StatusNotice tone="error" role="alert" className="border-0 bg-transparent p-0">
          {model.errorText}
        </StatusNotice>
      ) : null}
      {model.errorText ? (
        <Button shape="pill" variant="solid" onClick={model.reloadResults}>
          {t('structureRun.reloadResults')}
        </Button>
      ) : null}
      <div className="flex gap-2">
        {summary?.canCancel ? (
          <Button shape="pill" variant="solid" disabled={model.actions.pending} onClick={model.actions.cancel}>
            {t('common.cancel')}
          </Button>
        ) : null}
        {canRetry ? (
          <Button shape="pill" variant="solid" disabled={model.actions.pending} onClick={model.actions.retry}>
            {canRetryPublication ? t('structureRun.retryPublication') : t('common.retry')}
          </Button>
        ) : null}
        {summary?.canRegenerate ? (
          <Button shape="pill" variant="solid" disabled={model.actions.pending} onClick={model.actions.regenerate}>
            {t('structureRun.regenerateResults')}
          </Button>
        ) : null}
      </div>
      <Disclosure
        open={expanded}
        onToggle={(event) => onExpandedChange(event.currentTarget.open)}
        summary={t('structureRun.details')}
      >
        <div className="space-y-2">
          <StructureGoalDiagnosticsView state={model.goals} />
          <div>{t('structureRun.targets')}</div>
          {model.targets.map((target, index) => (
            <div key={target.targetId} className="min-w-0 space-y-1">
              <div className="flex min-w-0 justify-between gap-3">
                <span title={target.targetId}>{t('structureRun.target', { number: index + 1 })}</span>
                <span>{t(`structureRun.outcomes.${target.status}`)}</span>
                {!active && target.status !== 'verified' && summary?.state !== 'succeeded' ? (
                  <Button
                    shape="pill"
                    variant="solid"
                    disabled={model.actions.pending}
                    onClick={() => model.actions.retryTarget(target.targetId)}
                  >
                    {t('common.retry')}
                  </Button>
                ) : null}
              </div>
              <StructureCoverageView model={coverageSummaryModel(target.coverage, target.complete, t)} />
              {target.lineageSubjects.length || target.sourceLineageSubjects.length ? (
                <Disclosure
                  open={model.lineage.targetId === target.targetId}
                  onToggle={(event) => model.lineage.select(target, event.currentTarget.open)}
                  summary={t('structureRun.lineage.title')}
                >
                  {model.lineage.targetId === target.targetId ? <StructureLineageView state={model.lineage} /> : null}
                </Disclosure>
              ) : null}
            </div>
          ))}
          {model.moreTargets ? (
            <Button shape="pill" variant="solid" onClick={model.loadTargets} disabled={model.loadingTargets}>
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
            <Button shape="pill" variant="solid" onClick={model.loadActivities} disabled={model.loadingActivities}>
              {t('structureRun.moreActivities')}
            </Button>
          ) : null}
        </div>
      </Disclosure>
    </div>
  );
}
