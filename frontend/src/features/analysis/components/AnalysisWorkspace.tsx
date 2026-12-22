import type { ReactNode } from 'react';
import { errorMessage } from '@/lib/errors';
import { dataSourcePlatformLabel, dataSourceQualifiedName } from '@/lib/data-source-utils';
import { useTranslation } from 'react-i18next';
import { AnalysisEmptyState, AnalysisHeader } from '@/features/analysis/components/AnalysisPanels';
import { AndroidAnalysisView } from '@/features/analysis/components/AndroidAnalysisView';
import {
  LinuxAnalysisView,
  type LinuxServicesPanelRenderProps,
} from '@/features/analysis/components/LinuxAnalysisView';
import { WindowsAnalysisView } from '@/features/analysis/components/WindowsAnalysisView';
import type { AnalysisWorkspaceModel } from '@/features/analysis/use-analysis-workspace-model';
import { CapabilityProgressPanel } from '@/features/capability';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';

interface AnalysisWorkspaceProps {
  model: AnalysisWorkspaceModel;
  sidebar?: ReactNode;
  windowsRegistryPanel?: ReactNode;
  windowsEmailPanel?: ReactNode;
  windowsEventLogPanel?: ReactNode;
  windowsFileClassificationPanel?: ReactNode;
  windowsPluginPanel?: ReactNode;
  renderLinuxServicesPanel?: (props: LinuxServicesPanelRenderProps) => ReactNode;
  linuxPluginPanel?: ReactNode;
}

/** Pure analysis presentation surface. Runtime orchestration belongs to the feature model. */
export function AnalysisWorkspace({
  model,
  sidebar,
  windowsRegistryPanel,
  windowsEmailPanel,
  windowsEventLogPanel,
  windowsFileClassificationPanel,
  windowsPluginPanel,
  renderLinuxServicesPanel,
  linuxPluginPanel,
}: AnalysisWorkspaceProps) {
  const { t } = useTranslation();
  const selectedSource = model.readyDataSources.find((source) => source.id === model.selectedDataSourceId);
  return (
    <WorkspaceFrame>
      {model.hasCase ? (
        <WorkspaceCard
          className="flex w-60 min-w-0 shrink-0 overflow-hidden"
          aria-label={t('analysis.sidebar.treeLabel')}
        >
          {sidebar}
        </WorkspaceCard>
      ) : null}
      <WorkspaceCard className="flex flex-1 flex-col" aria-label={t('analysis.sidebar.treeLabel')}>
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          <AnalysisHeader
            loading={model.loading}
            hasCase={model.hasCase}
            onRefresh={model.refresh}
            selectedDataSourceId={model.selectedDataSourceId}
            sourceName={selectedSource ? dataSourceQualifiedName(selectedSource) : undefined}
            platformLabel={selectedSource ? dataSourcePlatformLabel(selectedSource) : undefined}
          />
          {model.artifactCapabilityRows.length > 0 && model.selectedPlatform ? (
            <div className="px-4 py-2">
              <CapabilityProgressPanel rows={model.artifactCapabilityRows} sources={model.readyDataSources} />
            </div>
          ) : null}

          {!model.hasCase && model.currentCaseIsSuccess ? (
            <AnalysisEmptyState />
          ) : model.selectedPlatform === 'windows' ? (
            <WindowsAnalysisView
              activeTab={model.activeTab}
              onActiveTabChange={model.setActiveTab}
              error={model.windowsError ? errorMessage(model.windowsError) : undefined}
              onRetry={model.refresh}
              loading={model.loading}
              systemInfo={model.systemInfo}
              evidenceSummary={model.evidenceSummary}
              registrySummary={model.registrySummary}
              registryStructured={model.registryStructured}
              browserSummary={model.browserSummary}
              emailSummary={model.emailSummary}
              eventLogSummary={model.eventLogSummary}
              eventLogView={model.eventLogView}
              eventLogLoadContextKey={model.eventLogLoadContextKey}
              onEventLogViewChange={model.setEventLogView}
              classificationBoard={model.classificationBoard}
              summaryPending={model.summaryPending}
              onDownloadSummary={model.downloadSummary}
              recoveryModel={model.recoveryModel}
              pluginModules={model.pluginModules}
              activePluginId={model.activePluginId}
              dataSourceId={model.selectedDataSourceId}
              result={model.selectedSourceResult}
              registryPanel={windowsRegistryPanel}
              emailPanel={windowsEmailPanel}
              eventLogPanel={windowsEventLogPanel}
              fileClassificationPanel={windowsFileClassificationPanel}
              pluginPanel={windowsPluginPanel}
            />
          ) : model.selectedPlatform === 'linux' ? (
            <LinuxAnalysisView
              activeTab={model.activeLinuxTab}
              onActiveTabChange={model.setActiveLinuxTab}
              error={model.linuxError ? errorMessage(model.linuxError) : undefined}
              onRetry={model.refresh}
              loading={model.loading}
              summary={model.linuxSummary}
              summaryLoading={model.linuxSummaryLoading}
              extractionRunning={model.extractionRunning}
              recoveryModel={model.recoveryModel}
              hasMore={model.linuxSummaryHasMore}
              loadingMore={model.linuxSummaryLoadingMore}
              loadMoreFailed={model.linuxSummaryLoadMoreFailed}
              loadStateKey={model.linuxSummaryLoadStateKey}
              loadContextKey={model.linuxLoadContextKey}
              onLoadMore={model.loadMoreLinuxSummary}
              onRetryLoadMore={model.retryLinuxSummaryLoad}
              pluginModules={model.pluginModules}
              activePluginId={model.activePluginId}
              dataSourceId={model.selectedDataSourceId}
              result={model.selectedSourceResult}
              renderServicesPanel={renderLinuxServicesPanel}
              pluginPanel={linuxPluginPanel}
            />
          ) : model.selectedPlatform === 'android' ? (
            <AndroidAnalysisView
              deviceInfo={model.androidDeviceInfo}
              packageSummary={model.androidPackages}
              activePanel={model.activeAndroidTab}
              loading={model.loading || model.androidLoading}
              error={model.androidError ? errorMessage(model.androidError) : undefined}
              hasMore={model.androidPackagesHasMore}
              loadingMore={model.androidPackagesLoadingMore}
              onRetry={model.refresh}
              onLoadMore={model.loadMoreAndroidPackages}
            />
          ) : null}
        </div>
      </WorkspaceCard>
    </WorkspaceFrame>
  );
}
