import { BarChart3, Shield } from '@/components/icons';
import { useTranslation } from 'react-i18next';
import { DashboardQueryState } from '@/features/dashboard/components/DashboardQueryState';
import { StatGrid, MetricCard } from '@/components/data-display';
import type { CaseOverviewSnapshot } from '@/types/models';

export function ArtifactStatsSection({
  data,
  isLoading,
  isError,
  error,
}: {
  data: CaseOverviewSnapshot['artifactFamilyCounts'] | undefined;
  isLoading?: boolean;
  isError?: boolean;
  error?: unknown;
}) {
  const { t } = useTranslation();
  return (
    <section>
      <DashboardQueryState isLoading={isLoading} isError={isError} error={error} hasData={data !== undefined}>
        <StatGrid
          collapseZeros
          hiddenNote={(hidden) => t('dashboard.metricsHidden', { count: hidden })}
          className="mt-3 grid grid-cols-2 gap-3 md:grid-cols-4"
        >
          <MetricCard label={t('dashboard.artifacts.familyCount')} value={data?.length ?? 0} icon={Shield} size="lg" />
          <MetricCard
            label={t('dashboard.artifacts.recordCount')}
            value={(data?.reduce((sum, a) => sum + a.count, 0n) ?? 0n).toLocaleString()}
            icon={BarChart3}
            size="lg"
          />
        </StatGrid>
        {data && data.length > 0 ? (
          <div className="mt-3 rounded-none bg-transparent p-4">
            <div className="mb-2 font-mono text-[11px] uppercase tracking-wider text-forensics-muted-light">
              {t('dashboard.artifacts.details')}
            </div>
            <div className="flex flex-wrap gap-1.5">
              {data.map((a) => (
                <div
                  key={a.family}
                  className="flex items-center gap-1.5 rounded-badge bg-forensics-soft px-2 py-0.5 text-[11px]"
                >
                  <span className="font-mono text-forensics-text">{a.family}</span>
                  <span className="font-mono text-forensics-muted-light">{a.count.toString()}</span>
                </div>
              ))}
            </div>
          </div>
        ) : null}
      </DashboardQueryState>
    </section>
  );
}
