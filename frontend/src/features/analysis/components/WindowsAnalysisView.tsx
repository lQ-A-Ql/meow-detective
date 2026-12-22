import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Tabs, TabsContent } from '@/app/components/ui/tabs';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import {
  AnalysisErrorBanner,
  AnalysisLoadingPanel,
  AnalysisReportPanel,
  BrowserHistoryPanel,
  EvidenceClassificationPanel,
  SystemInfoPanel,
} from '@/features/analysis/components/AnalysisPanels';
import type {
  FileClassificationBoard as FileClassificationBoardData,
  AnalysisSystemInfo,
  BrowserHistorySummary,
  EmailExtractionSummary,
  EvidenceClassificationSummary,
  EvtxEventSummary,
  EvtxEventView,
  RegistryExtractionSummary,
  RegistryStructuredSummary,
  PluginModule,
} from '@/types/models';
import type { AnalysisTabKey } from '@/features/analysis/types';
import { DeletedRecoveryPanel } from '@/features/recovery';
import type { DeletedRecoveryViewModel } from '@/features/recovery';
import type { ReceiptRef } from '@/types/evidenceReference';

interface QueryState<T> {
  data?: T;
  isLoading: boolean;
}

interface InfiniteQueryState<T> extends QueryState<T> {
  hasNextPage?: boolean;
  isFetchingNextPage: boolean;
  isFetchNextPageError: boolean;
  dataUpdatedAt: number;
  fetchNextPage: () => Promise<unknown>;
  refetch: () => Promise<unknown>;
}

export interface WindowsAnalysisViewProps {
  activeTab: AnalysisTabKey;
  onActiveTabChange: (tab: AnalysisTabKey) => void;
  error?: string;
  onRetry: () => void;
  loading: boolean;
  systemInfo: QueryState<AnalysisSystemInfo>;
  evidenceSummary: QueryState<EvidenceClassificationSummary>;
  registrySummary: QueryState<RegistryExtractionSummary>;
  registryStructured?: RegistryStructuredSummary;
  browserSummary: QueryState<BrowserHistorySummary>;
  emailSummary: QueryState<EmailExtractionSummary>;
  eventLogSummary: InfiniteQueryState<EvtxEventSummary>;
  eventLogView: EvtxEventView;
  eventLogLoadContextKey: string;
  onEventLogViewChange: (view: EvtxEventView) => void;
  classificationBoard: QueryState<FileClassificationBoardData>;
  summaryPending: boolean;
  onDownloadSummary: () => void;
  recoveryModel: DeletedRecoveryViewModel;
  pluginModules?: PluginModule[];
  activePluginId?: string;
  dataSourceId?: string;
  result?: ReceiptRef;
  registryPanel?: ReactNode;
  emailPanel?: ReactNode;
  eventLogPanel?: ReactNode;
  fileClassificationPanel?: ReactNode;
  pluginPanel?: ReactNode;
}

export function WindowsAnalysisView({
  activeTab,
  onActiveTabChange,
  error,
  onRetry,
  loading,
  systemInfo,
  evidenceSummary,
  browserSummary,
  emailSummary,
  eventLogSummary,
  classificationBoard,
  summaryPending,
  onDownloadSummary,
  recoveryModel,
  registryPanel,
  emailPanel,
  eventLogPanel,
  fileClassificationPanel,
  pluginPanel,
}: WindowsAnalysisViewProps) {
  const { t } = useTranslation();

  return (
    <Tabs
      value={activeTab}
      onValueChange={(value) => onActiveTabChange(value as AnalysisTabKey)}
      className="h-full min-h-0 flex-1 gap-0"
    >
      <TabsContent
        value="registry"
        className="registry-analysis-content m-0 min-h-0 flex-1 data-[state=active]:flex data-[state=inactive]:hidden"
      >
        {registryPanel}
      </TabsContent>
      <ScrollArea className={activeTab === 'registry' ? 'hidden' : 'min-h-0 flex-1'} viewportClassName="p-6">
        {error ? <AnalysisErrorBanner message={error} onRetry={onRetry} /> : null}
        {loading ? (
          <AnalysisLoadingPanel text={t('analysis.loading.case')} />
        ) : (
          <>
            <TabsContent value="system" className="m-0 data-[state=inactive]:hidden">
              {systemInfo.isLoading ? (
                <AnalysisLoadingPanel text={t('analysis.loading.systemInfo')} />
              ) : (
                <SystemInfoPanel systemInfo={systemInfo.data} />
              )}
            </TabsContent>

            <TabsContent value="evidence" className="m-0 data-[state=inactive]:hidden">
              {evidenceSummary.isLoading ? (
                <AnalysisLoadingPanel text={t('analysis.loading.evidence')} />
              ) : (
                <EvidenceClassificationPanel summary={evidenceSummary.data} />
              )}
            </TabsContent>

            <TabsContent value="browser" className="m-0 data-[state=inactive]:hidden">
              {browserSummary.isLoading ? (
                <AnalysisLoadingPanel text={t('analysis.loading.browser')} />
              ) : (
                <BrowserHistoryPanel summary={browserSummary.data} />
              )}
            </TabsContent>

            <TabsContent value="email" className="m-0 data-[state=inactive]:hidden">
              {emailSummary.isLoading ? <AnalysisLoadingPanel text={t('analysis.loading.email')} /> : emailPanel}
            </TabsContent>

            <TabsContent value="eventlogs" className="m-0 data-[state=inactive]:hidden">
              {eventLogSummary.isLoading ? (
                <AnalysisLoadingPanel text={t('analysis.loading.eventLogs')} />
              ) : (
                eventLogPanel
              )}
            </TabsContent>

            <TabsContent value="files" className="m-0 data-[state=inactive]:hidden">
              {classificationBoard.isLoading ? (
                <AnalysisLoadingPanel text={t('analysis.loading.files')} />
              ) : (
                fileClassificationPanel
              )}
            </TabsContent>

            <TabsContent value="report" className="m-0 data-[state=inactive]:hidden">
              <AnalysisReportPanel pending={summaryPending} onDownload={onDownloadSummary} />
            </TabsContent>

            <TabsContent value="deletedRecovery" className="m-0 data-[state=inactive]:hidden">
              <DeletedRecoveryPanel model={recoveryModel} />
            </TabsContent>

            <TabsContent value="plugin" className="m-0 data-[state=inactive]:hidden">
              {pluginPanel}
            </TabsContent>
          </>
        )}
      </ScrollArea>
    </Tabs>
  );
}
