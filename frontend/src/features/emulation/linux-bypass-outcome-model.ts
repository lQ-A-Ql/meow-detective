import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { EmulationWorkspaceModel } from './use-emulation-workspace-model';
import type { EmulationLinuxBypassInspection, EmulationLinuxBypassResult } from '@/types/models';
import { LINUX_BYPASS_BLOCKER_KEYS as BLOCKER_KEYS, LINUX_BYPASS_METHOD_KEYS as METHOD_KEYS } from '@/design/emulation';

function enumKey(keys: Partial<Record<number, string>>, value: number): string {
  const key = keys[value];
  if (!key) throw new Error('Emulation result enum is invalid');
  return key;
}

export interface LinuxBypassOutcomePresentation {
  title: string;
  description: string;
  reasonLabel: string;
  reason?: string;
  details: { key: string; label: string; value: string }[];
  launchLabel: string;
  releaseLabel: string;
}

type Translate = (key: string) => string;

function booleanLabel(value: boolean | null | undefined, t: Translate): string {
  const state = value === null || value === undefined ? 'unknown' : value ? 'yes' : 'no';
  return t(`emulationPage.bypassUnavailable.inspection.${state}`);
}

export function presentLinuxBypassOutcome(
  result: EmulationLinuxBypassResult,
  inspection: EmulationLinuxBypassInspection | undefined,
  t: Translate,
): LinuxBypassOutcomePresentation {
  const values: [string, string][] = inspection
    ? [
        ['filesystem', inspection.filesystem],
        ['recommendedMethod', t(enumKey(METHOD_KEYS, inspection.recommendedMethod))],
        ['volumeReflink', booleanLabel(inspection.volumeReflinkEnabled, t)],
        ['targetInodeReflink', booleanLabel(inspection.targetInodeReflink, t)],
        ['logClean', t(`emulationPage.bypassUnavailable.inspection.${inspection.logClean ? 'clean' : 'dirty'}`)],
      ]
    : [];
  return {
    title: t('emulationPage.bypassUnavailable.title'),
    description: t('emulationPage.bypassUnavailable.description'),
    reasonLabel: t('emulationPage.bypassUnavailable.reasonLabel'),
    reason: result.reason !== undefined ? t(enumKey(BLOCKER_KEYS, result.reason)) : undefined,
    details: values.map(([key, value]) => ({
      key,
      label: t(`emulationPage.bypassUnavailable.inspection.${key}`),
      value,
    })),
    launchLabel: t('emulationPage.bypassUnavailable.actions.launchWithoutBypass'),
    releaseLabel: t('emulationPage.bypassUnavailable.actions.release'),
  };
}

export function useLinuxBypassOutcomePanelModel(model: EmulationWorkspaceModel) {
  const { t } = useTranslation();
  const presentation = useMemo(() => {
    const outcome = model.linuxBypassOutcome;
    return outcome ? presentLinuxBypassOutcome(outcome.result, outcome.inspection, t) : undefined;
  }, [model.linuxBypassOutcome, t]);
  return {
    presentation,
    busy: model.bypassOutcomeBusy,
    onLaunch: model.launchWithoutBypass,
    onRelease: model.releasePreparedBypassSession,
  };
}
