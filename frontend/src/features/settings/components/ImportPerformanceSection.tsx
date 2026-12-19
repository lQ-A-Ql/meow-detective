import { useTranslation } from 'react-i18next';
import { Field, FieldHint, FieldLabel } from '@/app/components/ui/field';
import { Input } from '@/app/components/ui/input';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/app/components/ui/select';
import type { LocalSettings, ResourceProfile } from '@/lib/settings';
import { parseResourceProfile } from '@/lib/settings';
import type { AppSettings } from '@/types/models';

interface Props {
  maxImportWorkers: string;
  maxAnalysisWorkers: string;
  importAnalysisMode: LocalSettings['importAnalysisMode'];
  resourceProfile?: ResourceProfile;
  setResourceProfile: (profile: ResourceProfile) => void;
  activeResourcePolicy?: AppSettings['activeResourcePolicy'];
  setSettings: React.Dispatch<React.SetStateAction<LocalSettings>>;
}

export function ImportPerformanceSection({
  maxImportWorkers,
  maxAnalysisWorkers,
  importAnalysisMode,
  resourceProfile,
  setResourceProfile,
  activeResourcePolicy,
  setSettings,
}: Props) {
  const { t } = useTranslation();
  return (
    <div className="max-w-4xl space-y-5">
      <h2 className="mb-5 text-[14px] text-forensics-ink">{t('settings.sections.importPerformance.title')}</h2>
      <Field layout="row">
        <FieldLabel htmlFor="settings-resource-profile">{t('settings.resourceProfile.label')}</FieldLabel>
        <Select
          value={resourceProfile ?? ''}
          disabled={!resourceProfile}
          onValueChange={(value) => setResourceProfile(parseResourceProfile(value))}
        >
          <SelectTrigger id="settings-resource-profile">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="standard">standard</SelectItem>
            <SelectItem value="workstation">workstation</SelectItem>
          </SelectContent>
        </Select>
        <FieldHint>{t('settings.resourceProfile.hint')}</FieldHint>
      </Field>
      <p data-testid="active-resource-profile" className="text-sm text-forensics-muted">
        {t('settings.resourceProfile.active', {
          profile: activeResourcePolicy?.profile ?? t('settings.resourceProfile.unavailable'),
        })}
        {activeResourcePolicy &&
          ` · root ${activeResourcePolicy.rootBytes / 1048576n} MiB · resident ${activeResourcePolicy.residentTargetBytes / 1048576n} MiB`}
      </p>
      <Field layout="row">
        <FieldLabel htmlFor="settings-import-workers">
          {t('settings.sections.importPerformance.maxImportWorkers')}
        </FieldLabel>
        <Input
          id="settings-import-workers"
          value={maxImportWorkers}
          inputMode="numeric"
          variant="numeric"
          onChange={(event) => setSettings((current) => ({ ...current, maxImportWorkers: event.target.value }))}
        />
        <FieldHint>{t('settings.sections.importPerformance.maxImportWorkersHint')}</FieldHint>
      </Field>
      <Field layout="row">
        <FieldLabel htmlFor="settings-analysis-workers">
          {t('settings.sections.importPerformance.maxAnalysisWorkers')}
        </FieldLabel>
        <Input
          id="settings-analysis-workers"
          value={maxAnalysisWorkers}
          inputMode="numeric"
          variant="numeric"
          onChange={(event) => setSettings((current) => ({ ...current, maxAnalysisWorkers: event.target.value }))}
        />
        <FieldHint>{t('settings.sections.importPerformance.maxAnalysisWorkersHint')}</FieldHint>
      </Field>
      <Field layout="row">
        <FieldLabel htmlFor="settings-import-mode">
          {t('settings.sections.importPerformance.importAnalysisMode')}
        </FieldLabel>
        <Select
          value={importAnalysisMode}
          onValueChange={(value) =>
            setSettings((current) => ({
              ...current,
              importAnalysisMode:
                value === 'fullContent'
                  ? 'fullContent'
                  : value === 'budgetedContent'
                    ? 'budgetedContent'
                    : 'metadataOnly',
            }))
          }
        >
          <SelectTrigger id="settings-import-mode">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="metadataOnly">{t('settings.sections.importPerformance.metadataOnly')}</SelectItem>
            <SelectItem value="budgetedContent">{t('settings.sections.importPerformance.budgetedContent')}</SelectItem>
            <SelectItem value="fullContent">{t('settings.sections.importPerformance.fullContent')}</SelectItem>
          </SelectContent>
        </Select>
        <FieldHint>{t('settings.sections.importPerformance.importAnalysisModeHint')}</FieldHint>
      </Field>
    </div>
  );
}
