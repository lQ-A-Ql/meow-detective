import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { DenseColumn, DenseDataTable } from '@/components/tables/DenseDataTable';
import { DenseDataTableFrame } from '@/components/tables/DenseDataTableFrame';
import type { PluginArtifactEntry } from '@/types/models';

const DYNAMIC_ATTR_COLUMN_CAP = 6;

function attrText(value: unknown): string {
  if (value === null || value === undefined) return '';
  if (typeof value === 'string') return value;
  if (typeof value === 'number' || typeof value === 'boolean' || typeof value === 'bigint') return String(value);
  return JSON.stringify(value, (_key, entry: unknown) => (typeof entry === 'bigint' ? entry.toString() : entry));
}

function confidenceText(confidence?: number): string {
  return confidence === undefined ? '' : `${Math.round(confidence * 100)}%`;
}

/**
 * Dynamic columns come from the attrs keys of the currently loaded rows:
 * keys ranked by row coverage (desc), first-seen order breaks ties, capped at
 * DYNAMIC_ATTR_COLUMN_CAP so the table stays readable for chatty plugins.
 */
export function deriveDynamicAttrKeys(rows: readonly PluginArtifactEntry[]): string[] {
  const counts = new Map<string, number>();
  for (const row of rows) {
    for (const key of Object.keys(row.attrs)) {
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  return [...counts.entries()]
    .sort((a, b) => b[1] - a[1])
    .slice(0, DYNAMIC_ATTR_COLUMN_CAP)
    .map(([key]) => key);
}

export function PluginFamilyAttrsDetail({ entry }: { entry: PluginArtifactEntry }) {
  const { t } = useTranslation();
  const attrs = Object.entries(entry.attrs);
  return (
    <div className="bg-transparent px-3 py-2">
      <div className="mb-1 flex min-w-0 items-center gap-2 text-[11px] text-forensics-text">
        <span className="shrink-0 text-forensics-muted">{t('pluginModule.attrsTitle')}</span>
        <span className="min-w-0 truncate" title={entry.title}>
          {entry.title}
        </span>
      </div>
      {attrs.length === 0 ? (
        <div className="text-[11px] text-forensics-muted">{t('pluginModule.attrsEmpty')}</div>
      ) : (
        <dl className="space-y-0.5">
          {attrs.map(([key, value]) => (
            <div key={key} className="flex min-w-0 gap-2 text-[11px]">
              <dt className="w-44 shrink-0 truncate font-mono text-forensics-muted" title={key}>
                {key}
              </dt>
              <dd className="min-w-0 break-all font-mono text-forensics-text-secondary">{attrText(value) || '-'}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  );
}

export interface PluginFamilyTableViewProps {
  rows: PluginArtifactEntry[];
  totalCount: bigint;
  truncated: boolean;
  isLoading: boolean;
  isError: boolean;
  hasMore: boolean;
  loadingMore: boolean;
  loadMoreFailed: boolean;
  loadContextKey: string;
  loadStateKey: number;
  selectedRowKey?: string;
  onRowClick: (row: PluginArtifactEntry) => void;
  onReachEnd: () => void;
  onRetry: () => void;
}

export function PluginFamilyTableView({
  rows,
  totalCount,
  truncated,
  isLoading,
  isError,
  hasMore,
  loadingMore,
  loadMoreFailed,
  loadContextKey,
  loadStateKey,
  selectedRowKey,
  onRowClick,
  onReachEnd,
  onRetry,
}: PluginFamilyTableViewProps) {
  const { t } = useTranslation();
  const dynamicKeys = useMemo(() => deriveDynamicAttrKeys(rows), [rows]);

  const columns = useMemo<DenseColumn<PluginArtifactEntry>[]>(() => {
    const fixed: DenseColumn<PluginArtifactEntry>[] = [
      {
        key: 'title',
        title: t('pluginModule.columns.title'),
        className: 'min-w-[180px]',
        text: (row) => row.title,
        filterable: true,
        render: (row) => row.title || '-',
      },
      {
        key: 'summary',
        title: t('pluginModule.columns.summary'),
        className: 'min-w-[240px]',
        text: (row) => row.summary,
        render: (row) => row.summary || '-',
      },
      {
        key: 'confidence',
        title: t('pluginModule.columns.confidence'),
        className: 'w-[90px]',
        text: (row) => confidenceText(row.confidence),
        render: (row) => confidenceText(row.confidence) || '-',
      },
      {
        key: 'sourcePath',
        title: t('pluginModule.columns.sourcePath'),
        className: 'min-w-[220px]',
        text: (row) => row.sourcePath,
        filterable: true,
        render: (row) => row.sourcePath || '-',
      },
    ];
    const dynamic: DenseColumn<PluginArtifactEntry>[] = dynamicKeys.map((key) => ({
      key: `attr:${key}`,
      title: key,
      className: 'min-w-[140px]',
      text: (row) => attrText(row.attrs[key]),
      render: (row) => attrText(row.attrs[key]) || '-',
    }));
    return [...fixed, ...dynamic];
  }, [dynamicKeys, t]);

  const selectedEntry = selectedRowKey ? rows.find((row) => row.artifactId === selectedRowKey) : undefined;

  return (
    <div className="space-y-1">
      {isLoading ? <div className="px-1 text-[11px] text-forensics-muted">{t('pluginModule.loading')}</div> : null}
      {!isLoading && (rows.length < totalCount || truncated) ? (
        <div className="flex flex-wrap items-center gap-2 px-1 text-[11px]">
          <span className="font-mono text-forensics-muted">
            {t('pluginModule.loadProgress', { loaded: rows.length, total: totalCount })}
          </span>
          {truncated && totalCount > 0 ? (
            <span className="text-forensics-warning-text">{t('pluginModule.truncatedWarning')}</span>
          ) : null}
        </div>
      ) : null}
      <DenseDataTableFrame rowCount={rows.length}>
        <DenseDataTable
          rows={rows}
          columns={columns}
          getRowKey={(row) => row.artifactId}
          selectedRowKey={selectedRowKey}
          onRowClick={onRowClick}
          emptyTitle={t('pluginModule.empty.title')}
          emptyDescription={t('pluginModule.empty.description')}
          filterable
          horizontalScroll
          loadContextKey={loadContextKey}
          loadStateKey={loadStateKey}
          hasMore={hasMore}
          loadingMore={loadingMore}
          loadMoreFailed={loadMoreFailed}
          loadMoreErrorText={t('pluginModule.loadError')}
          onReachEnd={onReachEnd}
          onRetryLoadMore={onRetry}
          initialLoadFailed={isError}
          initialLoadErrorText={t('pluginModule.loadError')}
          retryInitialLoadLabel={t('pluginModule.retry')}
          onRetryInitialLoad={onRetry}
        />
      </DenseDataTableFrame>
      {selectedEntry ? <PluginFamilyAttrsDetail entry={selectedEntry} /> : null}
    </div>
  );
}
