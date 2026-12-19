import {
  ResourceProfile,
  ImportAnalysisMode,
  type AppSettings as SettingsMessage,
} from '@/gen/proto/meow/application/settings/v1/settings_pb';
import type { AppSettings } from '@/types/models';

export const analysisModes = {
  metadataOnly: ImportAnalysisMode.METADATA_ONLY,
  budgetedContent: ImportAnalysisMode.BUDGETED_CONTENT,
  fullContent: ImportAnalysisMode.FULL_CONTENT,
};

export const resourceProfiles = {
  standard: ResourceProfile.STANDARD,
  workstation: ResourceProfile.WORKSTATION,
};

function profile(value: ResourceProfile, legacy = false): AppSettings['resourceProfile'] {
  if (value === ResourceProfile.STANDARD || (legacy && value === ResourceProfile.UNSPECIFIED)) return 'standard';
  if (value === ResourceProfile.WORKSTATION) return 'workstation';
  throw new Error('Resource profile is invalid');
}

export function settingsValue(value: SettingsMessage): AppSettings {
  let importAnalysisMode: AppSettings['importAnalysisMode'];
  switch (value.importAnalysisMode) {
    case ImportAnalysisMode.METADATA_ONLY:
      importAnalysisMode = 'metadataOnly';
      break;
    case ImportAnalysisMode.BUDGETED_CONTENT:
      importAnalysisMode = 'budgetedContent';
      break;
    case ImportAnalysisMode.FULL_CONTENT:
      importAnalysisMode = 'fullContent';
      break;
    default:
      throw new Error('Import analysis mode is invalid');
  }
  return {
    ...value,
    importAnalysisMode,
    resourceProfile: profile(value.resourceProfile, true),
    activeResourcePolicy: value.activeResourcePolicy
      ? { ...value.activeResourcePolicy, profile: profile(value.activeResourcePolicy.profile) }
      : undefined,
  };
}
