import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { ImportStatusPanel } from '@/features/jobs/components/ImportStatusPanel';
import { JobStatusCard } from '@/features/jobs/components/JobStatusCard';
import type { BottomDrawerModel } from '@/features/jobs/model/bottom-drawer-model';

interface BottomDrawerJobsProps {
  model: BottomDrawerModel;
  analysisProgress?: ReactNode;
  renderStructureRun?: (runId: string) => ReactNode;
}

export function BottomDrawerJobs({ model, analysisProgress, renderStructureRun }: BottomDrawerJobsProps) {
  const { t } = useTranslation();
  return (
    <ScrollArea
      className="min-h-0 min-w-0 overflow-hidden border-r border-forensics-border"
      // Radix wraps viewport content in an inline `display: table` div, which sizes to
      // min-content and pushes cards past the column; the jobs column never scrolls
      // horizontally, so force that wrapper back to block so cards fit the column.
      viewportClassName="min-w-0 overflow-x-hidden p-3 [&>div]:block!"
    >
      <div className="mb-2 flex min-w-0 items-center justify-between gap-2 text-[10px] font-light uppercase tracking-wider text-forensics-text-tertiary">
        <span className="shrink-0">{t('bottomDrawer.jobs.title')}</span>
        <span className="min-w-0 truncate text-right font-mono text-forensics-muted-light">
          {t('bottomDrawer.jobs.stats', {
            running: model.runningJobs.length,
            completed: model.completedJobs.length,
            partial: model.partialJobCount,
            failed: model.failedJobs.length,
          })}
        </span>
      </div>
      <div className="min-w-0 space-y-3 overflow-hidden">
        {analysisProgress}
        <ImportStatusPanel importSignals={model.importSignals} evidenceHashStatus={model.evidenceHashStatus} />
        {model.runningJobs.map((job) => (
          <JobStatusCard
            key={job.id}
            job={job}
            tone="running"
            phase={model.importSignals.phasesByJob[job.id]}
            renderStructureRun={renderStructureRun}
          />
        ))}
        {model.pendingJobs.map((job) => (
          <JobStatusCard key={job.id} job={job} tone="pending" renderStructureRun={renderStructureRun} />
        ))}
        {model.completedJobs.map((job) => (
          <JobStatusCard key={job.id} job={job} tone="completed" renderStructureRun={renderStructureRun} />
        ))}
        {model.failedJobs.map((job) => (
          <JobStatusCard key={job.id} job={job} tone="failed" renderStructureRun={renderStructureRun} />
        ))}
        {model.warningJobs.map((job) => (
          <JobStatusCard key={job.id} job={job} tone="warning" renderStructureRun={renderStructureRun} />
        ))}
        {model.cancellingJobs.map((job) => (
          <JobStatusCard key={job.id} job={job} tone="cancelling" renderStructureRun={renderStructureRun} />
        ))}
        {model.cancelledJobs.map((job) => (
          <JobStatusCard key={job.id} job={job} tone="cancelled" renderStructureRun={renderStructureRun} />
        ))}
      </div>
    </ScrollArea>
  );
}
