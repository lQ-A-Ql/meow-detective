import { AppSettings } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import { protobufValue } from './protobuf';
import { analysisModes, resourceProfiles, settingsValue } from './settings-codec';
import {
  GetSettingsRequestSchema,
  GetSettingsResponseSchema,
  SaveSettingsRequestSchema,
  SaveSettingsResponseSchema,
} from '@/gen/proto/meow/application/settings/v1/settings_pb';

export async function getAppSettings(): Promise<AppSettings> {
  const response = await apiClient.requestProto(
    COMMANDS.settings.GET_APP_SETTINGS,
    GetSettingsRequestSchema,
    {},
    GetSettingsResponseSchema,
  );
  return settingsValue(protobufValue(response.result));
}

export async function saveAppSettings(settings: AppSettings): Promise<AppSettings> {
  const response = await apiClient.requestProto(
    COMMANDS.settings.SAVE_APP_SETTINGS,
    SaveSettingsRequestSchema,
    {
      settings: {
        ...settings,
        importAnalysisMode: analysisModes[settings.importAnalysisMode],
        resourceProfile: resourceProfiles[settings.resourceProfile],
        activeResourcePolicy: undefined,
      },
    },
    SaveSettingsResponseSchema,
  );
  return settingsValue(protobufValue(response.result));
}
