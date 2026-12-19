import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { errorMessage } from '@/lib/errors';
import {
  formatPathList,
  parsePathList,
  parsePositiveByteLimit,
  readLocalSettings,
  validatePathList,
  writeLocalSettings,
  type ResourceProfile,
} from '@/lib/settings';
import { useAppSettings, useSaveAppSettings } from '@/features/settings/hooks';

function parseOptionalPositiveInt(value: string): number | undefined {
  const trimmed = value.trim();
  if (!trimmed) {
    return undefined;
  }
  const parsed = Number(trimmed);
  if (!Number.isSafeInteger(parsed) || parsed <= 0 || parsed > 4_294_967_295) {
    return 0;
  }
  return parsed;
}

function parseRequiredPositiveInt(value: string): number {
  const trimmed = value.trim();
  if (!trimmed) {
    return 0;
  }
  const parsed = Number(trimmed);
  if (!Number.isSafeInteger(parsed) || parsed <= 0 || parsed > 4_294_967_295) {
    return 0;
  }
  return parsed;
}

export function useSettingsPageModel() {
  const { t } = useTranslation();
  const [settings, setSettings] = useState(() => readLocalSettings());
  const [profileDraft, setResourceProfile] = useState<ResourceProfile>();
  const [settingsMessage, setSettingsMessage] = useState('');
  const appSettings = useAppSettings();
  const saveAppSettings = useSaveAppSettings();
  const resourceProfile = profileDraft ?? appSettings.data?.resourceProfile;

  useEffect(() => {
    const remote = appSettings.data;
    if (!remote) {
      return;
    }
    setSettings((current) => ({
      ...current,
      caseRoot: remote.caseRoot,
      imageSearchPaths: formatPathList(remote.imageSearchPaths),
      devEventTrace: remote.devEventTrace,
      maxImportWorkers: remote.maxImportWorkers?.toString() ?? '',
      maxAnalysisWorkers: remote.maxAnalysisWorkers?.toString() ?? '',
      importAnalysisMode: remote.importAnalysisMode,
      hexChunkBytes: remote.hexChunkBytes.toString(),
      maxViewerRangeLength: remote.maxViewerRangeLength.toString(),
      maxInlineImagePreviewBytes: remote.maxInlineImagePreviewBytes.toString(),
      maxInlineMediaPreviewBytes: remote.maxInlineMediaPreviewBytes.toString(),
    }));
  }, [appSettings.data]);

  async function saveSettings() {
    if (!resourceProfile) {
      setSettingsMessage(t('settings.saveFailed'));
      return;
    }
    if (!settings.caseRoot.trim()) {
      setSettingsMessage(t('settings.validation.caseRootEmpty'));
      return;
    }
    if (!validatePathList(settings.imageSearchPaths)) {
      setSettingsMessage(t('settings.validation.imageSearchPathsInvalid'));
      return;
    }
    const maxImportWorkers = parseOptionalPositiveInt(settings.maxImportWorkers);
    const maxAnalysisWorkers = parseOptionalPositiveInt(settings.maxAnalysisWorkers);
    if (maxImportWorkers === 0 || maxAnalysisWorkers === 0) {
      setSettingsMessage(t('settings.validation.workersPositive'));
      return;
    }
    const hexChunkBytes = parseRequiredPositiveInt(settings.hexChunkBytes);
    const maxViewerRangeLength = parseRequiredPositiveInt(settings.maxViewerRangeLength);
    const maxInlineImagePreviewBytes = parsePositiveByteLimit(settings.maxInlineImagePreviewBytes);
    const maxInlineMediaPreviewBytes = parsePositiveByteLimit(settings.maxInlineMediaPreviewBytes);
    if (
      hexChunkBytes === 0 ||
      maxViewerRangeLength === 0 ||
      maxInlineImagePreviewBytes === null ||
      maxInlineMediaPreviewBytes === null
    ) {
      setSettingsMessage(t('settings.validation.previewPositive'));
      return;
    }
    setSettingsMessage('');
    try {
      const saved = await saveAppSettings.mutateAsync({
        caseRoot: settings.caseRoot,
        imageSearchPaths: parsePathList(settings.imageSearchPaths),
        devEventTrace: settings.devEventTrace,
        maxImportWorkers,
        maxAnalysisWorkers,
        importAnalysisMode: settings.importAnalysisMode,
        resourceProfile,
        hexChunkBytes,
        maxViewerRangeLength,
        maxInlineImagePreviewBytes,
        maxInlineMediaPreviewBytes,
      });
      const normalized = writeLocalSettings({
        caseRoot: saved.caseRoot,
        imageSearchPaths: formatPathList(saved.imageSearchPaths),
        devEventTrace: saved.devEventTrace,
        maxImportWorkers: saved.maxImportWorkers?.toString() ?? '',
        maxAnalysisWorkers: saved.maxAnalysisWorkers?.toString() ?? '',
        importAnalysisMode: saved.importAnalysisMode,
        hexChunkBytes: saved.hexChunkBytes.toString(),
        maxViewerRangeLength: saved.maxViewerRangeLength.toString(),
        maxInlineImagePreviewBytes: saved.maxInlineImagePreviewBytes.toString(),
        maxInlineMediaPreviewBytes: saved.maxInlineMediaPreviewBytes.toString(),
      });
      setSettings(normalized);
      setResourceProfile(undefined);
      setSettingsMessage(t('settings.saved'));
    } catch (error) {
      setSettingsMessage(errorMessage(error, t('settings.saveFailed')));
    }
  }

  return {
    settings,
    resourceProfile,
    setResourceProfile,
    activeResourcePolicy: appSettings.data?.activeResourcePolicy,
    setSettings,
    settingsMessage,
    savingSettings: saveAppSettings.isPending,
    saveSettings,
  };
}
