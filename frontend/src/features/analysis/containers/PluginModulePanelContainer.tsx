import { useMemo, useState } from 'react';
import { usePluginFamilyEntries } from '@/features/analysis/hooks';
import type { PluginModule } from '@/types/models';
import type { ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { WeChatWorkspaceContainer } from '@/features/analysis/containers/WeChatWorkspaceContainer';
import { PluginFamilyTableView } from '../components/panels/PluginFamilyTableView';
import { PluginModulePanelView } from '../components/panels/PluginModulePanelView';

function PluginFamilyTableContainer({
  dataSourceId,
  result,
  pluginId,
  family,
  expectedCount,
  loadContextKey,
}: {
  dataSourceId: string;
  result?: ReceiptRef;
  pluginId: string;
  family: string;
  expectedCount: bigint;
  loadContextKey: string;
}) {
  const query = usePluginFamilyEntries({ dataSourceId, result, pluginId, family });
  const rows = useMemo(() => query.data?.entries ?? [], [query.data]);
  const [selectedRowKey, setSelectedRowKey] = useState<string>();
  return (
    <PluginFamilyTableView
      rows={rows}
      totalCount={query.data?.totalCount ?? expectedCount}
      truncated={query.data?.truncated ?? false}
      isLoading={query.isLoading}
      isError={query.isError}
      hasMore={Boolean(query.hasNextPage)}
      loadingMore={query.isFetchingNextPage}
      loadMoreFailed={query.isFetchNextPageError}
      loadContextKey={loadContextKey}
      loadStateKey={query.dataUpdatedAt}
      selectedRowKey={selectedRowKey}
      onRowClick={(row) => {
        setSelectedRowKey((current) => (current === row.artifactId ? undefined : row.artifactId));
      }}
      onReachEnd={() => {
        void query.fetchNextPage();
      }}
      onRetry={() => {
        void query.refetch();
      }}
    />
  );
}

export interface PluginModulePanelProps {
  dataSourceId: string;
  result?: ReceiptRef;
  module: PluginModule;
  /** Source-context key; combined with pluginId/family to reset table state. */
  loadContextKey?: string;
}

/** Container wiring plugin family queries and WeChat workspace into pure view components. */
export function PluginModulePanelContainer({ dataSourceId, result, module, loadContextKey }: PluginModulePanelProps) {
  return (
    <PluginModulePanelView
      module={module}
      weChatPanel={
        module.pluginId === 'meow.plugin.wechat' ? (
          <WeChatWorkspaceContainer dataSourceId={dataSourceId} result={result} />
        ) : undefined
      }
      renderFamilyTable={(family, expectedCount) => (
        <PluginFamilyTableContainer
          dataSourceId={dataSourceId}
          result={result}
          pluginId={module.pluginId}
          family={family}
          expectedCount={expectedCount}
          loadContextKey={`${loadContextKey ?? ''}:${module.pluginId}:${family}`}
        />
      )}
    />
  );
}
