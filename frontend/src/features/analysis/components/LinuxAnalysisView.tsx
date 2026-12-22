import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import {
  AnalysisErrorBanner,
  AnalysisLoadingPanel,
  LinuxArtifactsPanel,
} from '@/features/analysis/components/AnalysisPanels';
import type { LinuxArtifactSummary, PluginModule } from '@/types/models';
import type { LinuxAnalysisTabKey } from '@/features/analysis/types';
import type { LinuxServicesPanelProps } from '@/features/analysis/use-linux-services-panel-model';
import { DeletedRecoveryPanel } from '@/features/recovery';
import type { DeletedRecoveryViewModel } from '@/features/recovery';
import type { ReceiptRef } from '@/types/evidenceReference';

export type LinuxServicesPanelRenderProps = LinuxServicesPanelProps;

export interface LinuxAnalysisViewProps {
  activeTab: LinuxAnalysisTabKey;
  onActiveTabChange: (tab: LinuxAnalysisTabKey) => void;
  error?: string;
  onRetry: () => void;
  loading: boolean;
  summary?: LinuxArtifactSummary;
  summaryLoading: boolean;
  extractionRunning: boolean;
  recoveryModel: DeletedRecoveryViewModel;
  hasMore?: boolean;
  loadingMore?: boolean;
  loadMoreFailed?: boolean;
  loadContextKey?: string;
  loadStateKey?: string | number;
  onLoadMore?: () => void;
  onRetryLoadMore?: () => unknown;
  pluginModules?: PluginModule[];
  activePluginId?: string;
  dataSourceId?: string;
  result?: ReceiptRef;
  renderServicesPanel?: (props: LinuxServicesPanelProps) => ReactNode;
  pluginPanel?: ReactNode;
}

export function LinuxAnalysisView({
  activeTab,
  error,
  onRetry,
  loading,
  summary,
  summaryLoading,
  extractionRunning,
  recoveryModel,
  hasMore,
  loadingMore,
  loadMoreFailed,
  loadContextKey,
  loadStateKey,
  onLoadMore,
  onRetryLoadMore,
  renderServicesPanel,
  pluginPanel,
}: LinuxAnalysisViewProps) {
  const { t } = useTranslation();

  return (
    <div className="flex h-full min-h-0 flex-1 flex-col gap-0">
      <ScrollArea className="min-h-0 flex-1" viewportClassName="p-6">
        {error ? <AnalysisErrorBanner message={error} onRetry={onRetry} /> : null}
        {activeTab === 'deletedRecovery' ? (
          <DeletedRecoveryPanel model={recoveryModel} />
        ) : activeTab === 'plugin' ? (
          pluginPanel
        ) : loading || summaryLoading ? (
          <AnalysisLoadingPanel text={loading ? t('analysis.loading.case') : t('analysis.loading.linuxArtifacts')} />
        ) : summary ? (
          <LinuxArtifactsPanel
            summary={summary}
            activeTab={activeTab}
            extractionRunning={extractionRunning}
            hasMore={hasMore}
            loadingMore={loadingMore}
            loadMoreFailed={loadMoreFailed}
            loadContextKey={loadContextKey}
            loadStateKey={loadStateKey}
            onLoadMore={onLoadMore}
            onRetryLoadMore={onRetryLoadMore}
            renderServicesPanel={renderServicesPanel}
          />
        ) : !error ? (
          <p role="status" className="flex h-64 items-center justify-center text-forensics-muted-lighter">
            {t('linuxArtifacts.noSummary')}
          </p>
        ) : null}
      </ScrollArea>
    </div>
  );
}
