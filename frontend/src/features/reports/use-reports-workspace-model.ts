import { useCallback, useState } from 'react';
import { toast } from 'sonner';
import i18n from '@/i18n';
import { useCurrentCase } from '@/lib/query/case-session';
import { useExportReport, useReportHistory, useSaveReport } from './hooks';
import { DEFAULT_REPORT_SCOPE, REPORT_FORMATS } from './report-config';
import {
  ReportFormat,
  ReportStatus,
  type ExportReportRequest,
  type ReportHistoryItem,
  type ReportScope,
} from '@/types/models';

export function useReportsWorkspaceModel() {
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const historyQuery = useReportHistory(caseId);
  const exportMutation = useExportReport();
  const saveMutation = useSaveReport();
  const [selectedFormat, setSelectedFormat] = useState<ReportFormat>(ReportFormat.HTML);
  const [exportScope, setExportScope] = useState<ReportScope>(DEFAULT_REPORT_SCOPE);
  const history = historyQuery.data ?? [];
  const runningCount = history.filter((item) => item.status === ReportStatus.RUNNING).length;
  const completedCount = history.filter((item) => item.status === ReportStatus.COMPLETED).length;
  const downloadReport = useCallback(
    (report: ReportHistoryItem) => {
      if (caseId) saveMutation.mutate({ caseId, report });
    },
    [caseId, saveMutation],
  );
  const generate = useCallback(
    (request: ExportReportRequest) => {
      exportMutation.mutate(request, {
        onSuccess: downloadReport,
        onError: (error: Error) => toast.error(i18n.t('reports.exportFailed'), { description: error.message }),
      });
    },
    [downloadReport, exportMutation],
  );
  const runExport = useCallback(() => {
    if (caseId) generate({ caseId, format: selectedFormat, scope: exportScope, analysisReceipts: [] });
  }, [caseId, exportScope, generate, selectedFormat]);
  const retryReport = useCallback(
    (report: ReportHistoryItem) => {
      if (caseId && report.request) generate({ ...report.request, caseId });
    },
    [caseId, generate],
  );
  const selectFormat = useCallback((value: string) => {
    const format = REPORT_FORMATS.find((format) => format.value.toString() === value);
    if (format) setSelectedFormat(format.value);
  }, []);
  const setScopeOption = useCallback(
    (option: (typeof import('./report-config').REPORT_SECTIONS)[number], checked: boolean) => {
      setExportScope((current) => ({ ...current, [option]: checked }));
    },
    [],
  );
  return {
    completedCount,
    runningCount,
    history,
    exportScope,
    selectedFormat,
    selectFormat,
    setScopeOption,
    runExport,
    downloadReport,
    retryReport,
    historyError: historyQuery.error,
    exportPending: exportMutation.isPending || !caseId,
    savePending: saveMutation.isPending,
  };
}

export type ReportsWorkspaceModel = ReturnType<typeof useReportsWorkspaceModel>;
