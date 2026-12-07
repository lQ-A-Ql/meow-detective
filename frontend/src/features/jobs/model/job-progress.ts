import type { ImportPhaseProgress, JobSnapshot } from '@/types/models';

export function jobHasPartialOutcome(job: JobSnapshot) {
  return job.partial || job.warningCount > 0 || job.skippedCount > 0 || job.failedCount > 0;
}

export function importPhaseProgress(phase: ImportPhaseProgress): number | null {
  return phase.phase === 'finalize' && phase.state === 'running' ? null : phase.percent;
}

export function activeJobProgress(job: JobSnapshot, phase?: ImportPhaseProgress): number | null {
  if (job.status === 'completed') return jobHasPartialOutcome(job) ? Math.min(job.progress, 99) : 100;
  if (job.status === 'pending') return 0;
  if (job.status === 'running' && phase?.jobId === job.id && importPhaseProgress(phase) === null) {
    return null;
  }
  const progress =
    job.status === 'running' && phase?.jobId === job.id ? Math.max(job.progress, phase.percent) : job.progress;
  return Math.max(0, Math.min(progress, 99));
}
