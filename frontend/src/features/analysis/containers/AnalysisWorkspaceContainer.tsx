import { AnalysisWorkspace } from '@/features/analysis/components/AnalysisWorkspace';
import { AnalysisSourceSidebar } from '@/features/analysis/containers/AnalysisSourceSidebarContainer';
import { EmailExtractionPanel } from '@/features/analysis/containers/EmailExtractionPanelContainer';
import { EventLogPanel } from '@/features/analysis/containers/EventLogPanelContainer';
import { FileClassificationBoardContainer } from '@/features/analysis/containers/FileClassificationBoardContainer';
import { LinuxServicesPanelContainer } from '@/features/analysis/containers/LinuxServicesPanelContainer';
import { PluginWorkspaceContainer } from '@/features/analysis/containers/PluginWorkspaceContainer';
import { RegistryExtractionPanelContainer } from '@/features/analysis/containers/RegistryExtractionPanelContainer';
import { useAnalysisWorkspaceModel } from '@/features/analysis/use-analysis-workspace-model';

export function AnalysisWorkspaceContainer() {
  const model = useAnalysisWorkspaceModel();
  const activeWindowsPluginModule =
    model.activeTab === 'plugin'
      ? model.pluginModules?.find((module) => module.pluginId === model.activePluginId)
      : undefined;
  const activeLinuxPluginModule =
    model.activeLinuxTab === 'plugin'
      ? model.pluginModules?.find((module) => module.pluginId === model.activePluginId)
      : undefined;

  return (
    <AnalysisWorkspace
      model={model}
      sidebar={
        <AnalysisSourceSidebar
          dataSources={model.readyDataSources}
          selectedDataSourceId={model.selectedDataSourceId}
          disabled={model.analysisMutationPending}
          progress={model.labeledExtractionProgress}
          windowsNodeCounts={model.windowsNodeCounts}
          linuxNodeCounts={model.linuxNodeCounts}
          activeWindowsTab={model.activeTab}
          activeLinuxTab={model.activeLinuxTab}
          activeAndroidTab={model.activeAndroidTab}
          onSelectDataSource={model.selectDataSource}
          onWindowsTabChange={model.setActiveTab}
          onLinuxTabChange={model.setActiveLinuxTab}
          onAndroidTabChange={model.setActiveAndroidTab}
          pluginModules={model.pluginModules}
          activePluginId={model.activePluginId}
          onSelectPluginModule={model.selectPluginModule}
        />
      }
      windowsRegistryPanel={
        <RegistryExtractionPanelContainer
          summary={model.registrySummary.data}
          structured={model.registryStructured}
          dataSourceId={model.selectedDataSourceId}
        />
      }
      windowsEmailPanel={<EmailExtractionPanel summary={model.emailSummary.data} />}
      windowsEventLogPanel={
        <EventLogPanel
          summary={model.eventLogSummary.data}
          activeView={model.eventLogView}
          onActiveViewChange={model.setEventLogView}
          loadContextKey={model.eventLogLoadContextKey}
          loadStateKey={model.eventLogSummary.dataUpdatedAt}
          hasMore={Boolean(model.eventLogSummary.hasNextPage)}
          loadingMore={model.eventLogSummary.isFetchingNextPage}
          loadMoreFailed={model.eventLogSummary.isFetchNextPageError}
          onLoadMore={() => {
            void model.eventLogSummary.fetchNextPage();
          }}
          onRetryLoadMore={() => {
            return model.eventLogSummary.refetch();
          }}
        />
      }
      windowsFileClassificationPanel={<FileClassificationBoardContainer board={model.classificationBoard.data} />}
      windowsPluginPanel={
        model.selectedDataSourceId ? (
          <PluginWorkspaceContainer
            dataSourceId={model.selectedDataSourceId}
            result={model.selectedSourceResult}
            module={activeWindowsPluginModule}
            loadContextKey={model.selectedDataSourceId}
          />
        ) : null
      }
      renderLinuxServicesPanel={(props) => <LinuxServicesPanelContainer {...props} />}
      linuxPluginPanel={
        model.selectedDataSourceId ? (
          <PluginWorkspaceContainer
            dataSourceId={model.selectedDataSourceId}
            result={model.selectedSourceResult}
            module={activeLinuxPluginModule}
            loadContextKey={model.selectedDataSourceId}
          />
        ) : null
      }
    />
  );
}
