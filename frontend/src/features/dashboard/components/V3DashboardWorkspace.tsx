import type { ReactNode } from 'react';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { Tooltip } from '@/app/components/ui/tooltip';
import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { AnalysisEmptyState, AnalysisErrorBanner, AnalysisLoadingPanel } from '@/features/analysis';
import { ArtifactStatsSection } from '@/features/dashboard/components/ArtifactStatsSection';
import { BatchStatusSection } from '@/features/dashboard/components/BatchStatusSection';
import { CorrelationStatsSection } from '@/features/dashboard/components/CorrelationStatsSection';
import { DataSourceCoverageSection } from '@/features/dashboard/components/DataSourceCoverageSection';
import { GraphStatsSection } from '@/features/dashboard/components/GraphStatsSection';
import { PlatformCoverageSection } from '@/features/dashboard/components/PlatformCoverageSection';
import { TimelineOverviewSection } from '@/features/dashboard/components/TimelineOverviewSection';
import { errorMessage } from '@/lib/errors';
import type { V3DashboardModel } from '@/features/dashboard/use-v3-dashboard-model';
import { ContextBar } from '@/components/layout/ContextBar';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';

interface V3DashboardWorkspaceProps {
  model: V3DashboardModel;
  graphVisualization?: ReactNode;
}

export function V3DashboardWorkspace({ model, graphVisualization }: V3DashboardWorkspaceProps) {
  const { t } = useTranslation();
  return (
    <WorkspaceFrame>
      <WorkspaceCard className="flex flex-1 flex-col">
        <ContextBar align="end">
          <Tooltip content={t('dashboard.refresh')}>
            <Button
              aria-label={t('dashboard.refresh')}
              type="button"
              variant="forensicsGhost"
              size="iconSm"
              onClick={model.refresh}
              disabled={!model.hasCase || model.refreshing}
            >
              <ActionIcon name="refresh" />
            </Button>
          </Tooltip>
        </ContextBar>
        {!model.hasCase && model.currentCaseIsSuccess ? (
          <AnalysisEmptyState />
        ) : model.loading ? (
          <AnalysisLoadingPanel text={t('dashboard.loading')} />
        ) : (
          <ScrollArea className="min-h-0 flex-1" viewportClassName="workspace-scroll-viewport min-h-full space-y-3 p-3">
            {model.error ? <AnalysisErrorBanner message={errorMessage(model.error)} onRetry={model.refresh} /> : null}
            <GraphStatsSection
              data={model.graph.data}
              graphVisualization={graphVisualization}
              isLoading={model.graph.isLoading}
              isError={model.graph.isError}
              error={model.graph.error}
            />
            <div className="grid gap-3 xl:grid-cols-2">
              <DataSourceCoverageSection
                dataSources={model.overview.data?.dataSources}
                isLoading={model.overview.isLoading}
                isError={model.overview.isError}
                error={model.overview.error}
              />
              <TimelineOverviewSection
                total={model.overview.data?.timelineEventCount}
                isLoading={model.overview.isLoading}
                isError={model.overview.isError}
                isSuccess={model.overview.isSuccess}
                error={model.overview.error}
              />
              <ArtifactStatsSection
                data={model.overview.data?.artifactFamilyCounts}
                isLoading={model.overview.isLoading}
                isError={model.overview.isError}
                error={model.overview.error}
              />
              <CorrelationStatsSection
                data={model.overview.data?.correlationStatistics}
                isLoading={model.overview.isLoading}
                isError={model.overview.isError}
                error={model.overview.error}
              />
              <PlatformCoverageSection
                data={model.overview.data?.platformCoverage}
                isLoading={model.overview.isLoading}
                isError={model.overview.isError}
                error={model.overview.error}
              />
              <BatchStatusSection
                data={model.overview.data?.batchStatus}
                isLoading={model.overview.isLoading}
                isError={model.overview.isError}
                error={model.overview.error}
              />
            </div>
          </ScrollArea>
        )}
      </WorkspaceCard>
    </WorkspaceFrame>
  );
}
