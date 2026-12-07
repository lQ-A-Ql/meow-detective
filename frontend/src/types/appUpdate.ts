import type { UpdateInfo, UpdateProgress, UpdateRelease } from '@/gen/proto/meow/application/update/v1/update_pb';

export type AppUpdateRelease = Omit<UpdateRelease, '$typeName'>;
export type AppUpdateInfo = Omit<UpdateInfo, '$typeName' | 'available'> & {
  available?: AppUpdateRelease;
};
export type AppUpdateProgress = Omit<UpdateProgress, '$typeName' | 'phase'> & {
  phase: 'downloading' | 'verifying' | 'restarting';
};
