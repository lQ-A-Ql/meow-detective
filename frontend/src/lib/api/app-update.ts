import { apiClient, Channel } from './client';
import { COMMANDS } from './commands';
import type { AppUpdateInfo, AppUpdateProgress } from '@/types/appUpdate';
import {
  CheckUpdateRequestSchema,
  GetUpdateInfoRequestSchema,
  InstallUpdateRequestSchema,
  InstallUpdateResponseSchema,
  UpdateInfoResponseSchema,
  UpdateProgressSchema,
} from '@/gen/proto/meow/application/update/v1/update_pb';
import { decodeProto, protobufValue } from './protobuf';
import { appUpdateProgress } from './app-update-codec';

export async function getAppUpdateInfo(): Promise<AppUpdateInfo> {
  const response = await apiClient.requestProto(
    COMMANDS.appUpdate.INFO,
    GetUpdateInfoRequestSchema,
    {},
    UpdateInfoResponseSchema,
  );
  return protobufValue(response.result);
}

export async function checkAppUpdate(): Promise<AppUpdateInfo> {
  const response = await apiClient.requestProto(
    COMMANDS.appUpdate.CHECK,
    CheckUpdateRequestSchema,
    {},
    UpdateInfoResponseSchema,
  );
  return protobufValue(response.result);
}

export async function installAppUpdate(
  version: string,
  onProgress: (progress: AppUpdateProgress) => void,
): Promise<void> {
  const progress = new Channel<ArrayBuffer>((bytes) => {
    try {
      const value = decodeProto(UpdateProgressSchema, new Uint8Array(bytes));
      onProgress(appUpdateProgress(value));
    } catch (error) {
      progress.onmessage = () => {};
      queueMicrotask(() => {
        throw error;
      });
    }
  });
  const response = await apiClient.requestProto(
    COMMANDS.appUpdate.INSTALL,
    InstallUpdateRequestSchema,
    { version, channelId: progress.id },
    InstallUpdateResponseSchema,
  );
  protobufValue(response.result);
}
