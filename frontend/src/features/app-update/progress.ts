import type { AppUpdateProgress } from '@/types/appUpdate';

export function updateProgressPercent(progress?: AppUpdateProgress): number | undefined {
  const total = progress?.totalBytes;
  if (!total) return undefined;
  const downloaded = progress.downloadedBytes;
  return downloaded >= total ? 100 : Number((downloaded * 10000n) / total) / 100;
}
