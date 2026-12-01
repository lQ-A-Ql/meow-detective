import { useTranslation } from 'react-i18next';
import { Activity } from '@/components/icons';
import { AnalysisExtractionProgress } from '@/features/analysis/components/AnalysisPanels';
import type { AnalysisExtractionProgressInfo } from '@/features/analysis/types';
import type { DataSourceSummary } from '@/types/models';
import { dataSourceQualifiedName } from '@/lib/data-source-utils';

interface AnalysisProgressDrawerProps {
  source: DataSourceSummary;
  progress: AnalysisExtractionProgressInfo[];
  extractionRunning: boolean;
}

export function AnalysisProgressDrawer({ source, progress, extractionRunning }: AnalysisProgressDrawerProps) {
  const { t } = useTranslation();
  const sourceName = dataSourceQualifiedName(source);
  const hasVisibleProgress = extractionRunning || progress.some((item) => item.status !== 'idle');
  if (!hasVisibleProgress) {
    return null;
  }

  return (
    <section data-testid="analysis-progress-drawer" className="min-w-0 max-w-full overflow-hidden bg-transparent p-3">
      <div className="mb-3 flex min-w-0 items-center gap-2 text-[11px] text-forensics-text">
        <Activity size={13} className="shrink-0 text-forensics-muted-light" />
        <span className="shrink-0 font-light">{t('analysisProgress.title')}</span>
        <span className="min-w-0 truncate text-forensics-muted" title={sourceName}>
          {sourceName}
        </span>
      </div>
      <div className="space-y-2">
        {progress.map((item) => (
          <AnalysisExtractionProgress key={item.label} progress={item} />
        ))}
      </div>
    </section>
  );
}
