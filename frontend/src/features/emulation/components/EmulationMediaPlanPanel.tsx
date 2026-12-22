import { useTranslation } from 'react-i18next';
import { StatusBadge } from '@/components/status/StatusBadge';
import type { EmulationMediaPlan } from '@/types/models';

export function EmulationMediaPlanPanel({ plan }: { plan?: EmulationMediaPlan }) {
  const { t } = useTranslation();
  if (!plan) return null;
  return (
    <section className="space-y-2 rounded-shell bg-forensics-soft p-3 text-[11px]">
      <div className="font-medium">{t('emulationMedia.title')}</div>
      {plan.media.map((medium) => (
        <div key={medium.dataSourceId} className="flex flex-wrap items-center justify-between gap-2">
          <span>{medium.name}</span>
          {medium.dataSourceId === plan.bootDataSourceId ? (
            <StatusBadge
              variant="outline"
              label={t('emulationMedia.boot', { firmware: plan.firmware.toUpperCase() })}
            />
          ) : (
            <span className="text-forensics-muted">{t('emulationMedia.member')}</span>
          )}
        </div>
      ))}
      {plan.blockers.map((blocker) => (
        <div key={blocker} className="text-forensics-warning-text">
          {t(`emulationMedia.blockers.${blocker}`, { defaultValue: blocker })}
        </div>
      ))}
    </section>
  );
}
