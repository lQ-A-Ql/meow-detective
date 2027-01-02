import type { ReactNode } from 'react';
import { Activity, BarChart3, GitBranch, Layers, Shield } from '@/components/icons';
import { useTranslation } from 'react-i18next';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { MetricCard, StatGrid } from '@/components/data-display';
import { DashboardQueryState } from '@/features/dashboard/components/DashboardQueryState';
import type { GraphSnapshot } from '@/types/models';

export function GraphStatsSection({
  data,
  graphVisualization,
  isLoading,
  isError,
  error,
}: {
  data: GraphSnapshot | undefined;
  graphVisualization?: ReactNode;
  isLoading?: boolean;
  isError?: boolean;
  error?: unknown;
}) {
  const { t } = useTranslation();
  return (
    <section>
      <DashboardQueryState
        isLoading={Boolean(isLoading && !data)}
        isError={Boolean(isError)}
        error={error}
        hasData={Boolean(data)}
      >
        <StatGrid
          collapseZeros
          hiddenNote={(hidden) => t('dashboard.metricsHidden', { count: hidden })}
          className="mt-3 grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-5"
        >
          {data ? (
            <>
              <MetricCard
                label={t('dashboard.graph.nodes')}
                value={data.totalNodes.toString()}
                icon={GitBranch}
                size="lg"
              />
              <MetricCard
                label={t('dashboard.graph.edges')}
                value={data.totalEdges.toString()}
                icon={Activity}
                size="lg"
              />
              <MetricCard label={t('dashboard.graph.density')} value={data.density} icon={Layers} size="lg" />
              <MetricCard
                label={t('dashboard.graph.largestComponent')}
                value={
                  data.largestComponentSize === 0n
                    ? t('dashboard.graph.notCalculated')
                    : data.largestComponentSize.toString()
                }
                icon={BarChart3}
                size="lg"
              />
              <MetricCard
                label={t('dashboard.graph.nodeTypes')}
                value={Object.keys(data.nodeCountByType ?? {}).length}
                icon={Shield}
                size="lg"
              />
            </>
          ) : null}
        </StatGrid>
        {data && data.projectionStatus !== 'ready' && data.projectionStatus !== 'source' ? (
          <StatusNotice tone="warning" className="mt-3 px-3.5 py-2">
            {t(`dashboard.graph.projection.${data.projectionStatus ?? 'missing'}`)}
          </StatusNotice>
        ) : null}
        {data ? (
          <div className="mt-3 grid grid-cols-1 gap-3 md:grid-cols-2">
            <div>
              <div className="mb-1.5 font-mono text-[10px] uppercase tracking-wider text-forensics-muted-light">
                {t('dashboard.graph.byNodeType')}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {Object.entries(data.nodeCountByType ?? {}).map(([type, count]) => (
                  <div key={type} className="rounded-badge bg-forensics-soft px-2 py-0.5 text-[11px]">
                    <span className="font-mono text-forensics-text">{type}</span>
                    <span className="ml-1.5 font-mono text-forensics-muted-light">{count.toString()}</span>
                  </div>
                ))}
              </div>
            </div>
            <div>
              <div className="mb-1.5 font-mono text-[10px] uppercase tracking-wider text-forensics-muted-light">
                {t('dashboard.graph.byEdgeType')}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {Object.entries(data.edgeCountByType ?? {}).map(([type, count]) => (
                  <div key={type} className="rounded-badge bg-forensics-soft px-2 py-0.5 text-[11px]">
                    <span className="font-mono text-forensics-text">{type}</span>
                    <span className="ml-1.5 font-mono text-forensics-muted-light">{count.toString()}</span>
                  </div>
                ))}
              </div>
            </div>
          </div>
        ) : null}
      </DashboardQueryState>

      <div className="mt-3">{graphVisualization}</div>
    </section>
  );
}
