import { UpdatePhase, type UpdateProgress } from '@/gen/proto/meow/application/update/v1/update_pb';
import type { AppUpdateProgress } from '@/types/appUpdate';

export function appUpdateProgress(value: UpdateProgress): AppUpdateProgress {
  const phase =
    value.phase === UpdatePhase.DOWNLOADING
      ? 'downloading'
      : value.phase === UpdatePhase.VERIFYING
        ? 'verifying'
        : value.phase === UpdatePhase.RESTARTING
          ? 'restarting'
          : undefined;
  if (!phase) throw new Error('Application update phase is invalid');
  return { ...value, phase };
}
