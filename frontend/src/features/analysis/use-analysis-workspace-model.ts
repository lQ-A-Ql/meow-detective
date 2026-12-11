import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import {
  useFileClassificationBoard,
  useAnalysisSystemInfo,
  useAndroidDeviceInfo,
  useAndroidPackageSummary,
  useBrowserHistorySummary,
  useEmailExtractionSummary,
  useEvtxEventSummary,
  useEvidenceClassificationSummary,
  useLinuxArtifactSummary,
  usePluginModules,
  useRegistryExtractionSummary,
  useRegistryStructuredSummary,
} from '@/features/analysis/hooks';
import { refreshAnalysisQueries } from '@/features/analysis/refresh';
import { windowsNodeCounts as publishedWindowsNodeCounts } from './windows-node-counts';
import {
  AnalysisSourceEpoch,
  analysisSourceContextKey,
  type ExtractionCategory,
  type LinuxAnalysisTabKey,
  isExtractionCategory,
} from '@/features/analysis/types';
import { useCurrentCase, useDataSources } from '@/features/case/hooks';
import { useCapabilityMatrix, useSourceCapability } from '@/features/capability/hooks';
import { CapabilityKind, ReportFormat } from '@/types/models';
import { useExportReport, useSaveReport } from '@/features/reports/hooks';
import { DEFAULT_REPORT_SCOPE } from '@/features/reports/report-config';
import { selectAnalysisCandidates } from '@/features/analysis/capability-filter';
import { useDeletedRecoveryModel } from '@/features/recovery/hooks';
import { subscribeToEvent } from '@/lib/events/subscribers';
import { isApiErrorDto } from '@/lib/errors';
import { CAPABILITY_MATRIX_QUERY_KEY } from '@/features/cache-invalidation';
import { labeledProgress, useAnalysisStore } from '@/stores/analysis-store';
import type { AnalysisExtractionProgress, EvtxEventView } from '@/types/models';

export function useAnalysisWorkspaceModel() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const currentCase = useCurrentCase();
  const refetchCurrentCase = currentCase.refetch;
  const { data: dataSources } = useDataSources();
  const selectedDataSourceId = useAnalysisStore((state) => state.selectedDataSourceId);
  const setSelectedDataSourceId = useAnalysisStore((state) => state.setSelectedDataSourceId);
  const { data: capabilityMatrix } = useCapabilityMatrix();
  const readyDataSources = useMemo(
    () => selectAnalysisCandidates(dataSources, capabilityMatrix),
    [dataSources, capabilityMatrix],
  );
  const selectedDataSource = useMemo(
    () => readyDataSources.find((source) => source.id === selectedDataSourceId),
    [readyDataSources, selectedDataSourceId],
  );
  // Advisory only: artifacts/platformFacts rows never block entry; running/partial
  // states surface "抽取中/部分" hints while existing results stay visible.
  const artifactsCapability = useSourceCapability(selectedDataSource?.id, CapabilityKind.ARTIFACTS);
  const platformFactsCapability = useSourceCapability(selectedDataSource?.id, CapabilityKind.PLATFORM_FACTS);
  const selectedPlatform = selectedDataSource?.platform;
  const selectedSourceContextKey = analysisSourceContextKey(currentCase.data?.id, selectedDataSource);
  const sourceEpoch = useRef(new AnalysisSourceEpoch(selectedSourceContextKey)).current;
  const [analysisRefreshError, setAnalysisRefreshError] = useState<unknown>();
  const [eventLogView, setEventLogView] = useState<EvtxEventView>('boot');

  const systemInfo = useAnalysisSystemInfo(selectedDataSource);
  const evidenceSummary = useEvidenceClassificationSummary(selectedDataSource);
  const registrySummary = useRegistryExtractionSummary({ source: selectedDataSource, limit: 200 });
  const registryStructured = useRegistryStructuredSummary(selectedDataSource);
  const browserSummary = useBrowserHistorySummary({ source: selectedDataSource, limit: 200 });
  const emailSummary = useEmailExtractionSummary({ source: selectedDataSource, limit: 200 });
  const eventLogSummary = useEvtxEventSummary({
    source: selectedDataSource,
    view: eventLogView,
  });
  const linuxSummary = useLinuxArtifactSummary({ source: selectedDataSource, limit: 200 });
  const androidDeviceInfo = useAndroidDeviceInfo(selectedDataSource);
  const androidPackages = useAndroidPackageSummary({ source: selectedDataSource, limit: 100 });
  const pluginModulesQuery = usePluginModules(selectedDataSource);
  const classificationBoard = useFileClassificationBoard(selectedDataSource, 300);
  const summaryMutation = useExportReport();
  const saveReportMutation = useSaveReport();
  const resetSummaryMutation = summaryMutation.reset;
  const resetSaveReportMutation = saveReportMutation.reset;

  const extractionProgress = useAnalysisStore((state) => state.extractionProgress);
  const extractionRunning = useAnalysisStore((state) => state.extractionRunning);
  const activeTab = useAnalysisStore((state) => state.activeTab);
  const activeLinuxTab = useAnalysisStore((state) => state.activeLinuxTab);
  const activeAndroidTab = useAnalysisStore((state) => state.activeAndroidTab);
  const updateExtractionProgress = useAnalysisStore((state) => state.updateExtractionProgress);
  const resetExtractionProgress = useAnalysisStore((state) => state.resetExtractionProgress);
  const setExtractionRunning = useAnalysisStore((state) => state.setExtractionRunning);
  const setActiveTab = useAnalysisStore((state) => state.setActiveTab);
  const setActiveLinuxTab = useAnalysisStore((state) => state.setActiveLinuxTab);
  const setActiveAndroidTab = useAnalysisStore((state) => state.setActiveAndroidTab);
  const activePluginId = useAnalysisStore((state) => state.activePluginId);
  const setActivePluginId = useAnalysisStore((state) => state.setActivePluginId);
  const deletedRecovery = useDeletedRecoveryModel(
    selectedDataSource,
    (selectedPlatform === 'windows' && activeTab === 'deletedRecovery') ||
      (selectedPlatform === 'linux' && activeLinuxTab === 'deletedRecovery'),
  );

  const analysisMutationPending =
    summaryMutation.isPending ||
    saveReportMutation.isPending ||
    deletedRecovery.scanning ||
    deletedRecovery.reading ||
    deletedRecovery.exporting;

  const labeledExtractionProgress = useMemo(() => labeledProgress(extractionProgress, t), [extractionProgress, t]);
  const windowsNodeCounts = useMemo(
    () =>
      selectedPlatform === 'windows'
        ? publishedWindowsNodeCounts(registrySummary.data, browserSummary.data, emailSummary.data, eventLogSummary.data)
        : {},
    [selectedPlatform, registrySummary.data, browserSummary.data, emailSummary.data, eventLogSummary.data],
  );
  const linuxNodeCounts = useMemo<Partial<Record<LinuxAnalysisTabKey, bigint>>>(() => {
    const summary = selectedPlatform === 'linux' ? linuxSummary.data : undefined;
    const counts: Partial<Record<LinuxAnalysisTabKey, bigint>> = {};
    if (summary) {
      Object.assign(counts, {
        overview: summary.totalCount,
        journal: summary.journalCount + summary.textLogCount,
        login: summary.loginCount,
        commands: summary.bashCommandCount,
        packages: summary.aptEventCount,
        cron: summary.cronJobCount,
        sudo: summary.sudoEventCount,
        systemConfig: summary.systemConfigCount,
        webServices:
          summary.webSiteCount + summary.webAccessLogCount + summary.webErrorLogCount + summary.webFindingCount,
        mysqlServices: summary.mysqlConfigCount + summary.mysqlLogCount + summary.mysqlFindingCount,
        services: BigInt(
          summary.systemConfigs.filter(
            (row) => row.configKind === 'systemdServiceUnit' && (row.name ?? row.line).endsWith('.service'),
          ).length,
        ),
        docker: BigInt(
          summary.systemConfigs.filter(
            (row) => row.configKind === 'dockerContainer' || row.configKind === 'dockerImage',
          ).length,
        ),
      });
    }
    if (deletedRecovery.state === 'ready') {
      counts.deletedRecovery = deletedRecovery.total;
    }
    return counts;
  }, [deletedRecovery.state, deletedRecovery.total, linuxSummary.data, selectedPlatform]);

  const hasCase = Boolean(currentCase.data);
  const loading = currentCase.isLoading;
  const windowsError =
    currentCase.error ??
    systemInfo.error ??
    evidenceSummary.error ??
    registrySummary.error ??
    browserSummary.error ??
    emailSummary.error ??
    eventLogSummary.error ??
    classificationBoard.error ??
    summaryMutation.error ??
    saveReportMutation.error ??
    analysisRefreshError;
  const linuxError = currentCase.error ?? linuxSummary.error ?? analysisRefreshError;
  const androidError = currentCase.error ?? androidDeviceInfo.error ?? androidPackages.error ?? analysisRefreshError;

  useLayoutEffect(() => {
    if (sourceEpoch.sync(selectedSourceContextKey)) {
      setAnalysisRefreshError(undefined);
      resetExtractionProgress();
      resetSummaryMutation();
      resetSaveReportMutation();
      setExtractionRunning(false);
    }
  }, [
    resetExtractionProgress,
    resetSummaryMutation,
    resetSaveReportMutation,
    selectedSourceContextKey,
    setExtractionRunning,
    sourceEpoch,
  ]);

  useEffect(() => {
    if (!isApiErrorDto(classificationBoard.error) || classificationBoard.error.code !== 'CONFLICT') {
      return;
    }
    void refetchCurrentCase();
  }, [classificationBoard.error, refetchCurrentCase]);

  const retiredResult = [
    systemInfo.error,
    evidenceSummary.error,
    registrySummary.error,
    registryStructured.error,
    browserSummary.error,
    emailSummary.error,
    eventLogSummary.error,
    linuxSummary.error,
    pluginModulesQuery.error,
    classificationBoard.error,
    androidDeviceInfo.error,
    androidPackages.error,
  ].find((error) => isApiErrorDto(error) && error.code === 'ANALYSIS_RESULT_RETIRED');

  useEffect(() => {
    if (!retiredResult) {
      return;
    }
    void queryClient.invalidateQueries({
      queryKey: [...CAPABILITY_MATRIX_QUERY_KEY, currentCase.data?.id ?? null],
    });
  }, [currentCase.data?.id, queryClient, retiredResult]);

  useEffect(() => {
    if (!readyDataSources.length) {
      if (selectedDataSourceId) {
        sourceEpoch.sync(undefined);
        resetExtractionProgress();
        resetSummaryMutation();
        setExtractionRunning(false);
        setSelectedDataSourceId(undefined);
      }
      return;
    }

    if (!selectedDataSource) {
      const nextSource = readyDataSources[0];
      const nextContextKey = analysisSourceContextKey(currentCase.data?.id, nextSource);
      sourceEpoch.sync(nextContextKey);
      resetExtractionProgress();
      resetSummaryMutation();
      setExtractionRunning(false);
      setSelectedDataSourceId(nextSource.id);
    }
  }, [
    currentCase.data?.id,
    readyDataSources,
    resetExtractionProgress,
    resetSummaryMutation,
    selectedDataSource,
    selectedDataSourceId,
    sourceEpoch,
    setSelectedDataSourceId,
    setExtractionRunning,
  ]);

  useEffect(
    () => () => {
      sourceEpoch.sync(undefined);
    },
    [sourceEpoch],
  );

  useEffect(() => {
    // Coalesce high-frequency backend progress events before they reach the UI store.
    const pending = new Map<ExtractionCategory, AnalysisExtractionProgress>();
    let flushTimer: ReturnType<typeof setTimeout> | undefined;
    const applyProgress = (category: ExtractionCategory, progress: AnalysisExtractionProgress) => {
      const completed = progress.phase === 'completed';
      const failed = progress.phase === 'failed';
      updateExtractionProgress(category, {
        status: failed ? 'failed' : completed ? 'success' : 'running',
        scannedCount: progress.processedCandidates,
        artifactCount: progress.artifactCount,
        timelineEventCount: progress.timelineEventCount,
        totalCandidateCount: progress.totalCandidates,
        processedCandidateCount: progress.processedCandidates,
        structuredCandidateCount: progress.structuredCandidates,
        unsupportedCandidateCount: progress.unsupportedCandidates,
        textFallbackCandidateCount: progress.textFallbackCandidates,
        warningCandidateCount: progress.warningCandidates,
        checkpointHitCount: progress.checkpointHitCount,
        phase: progress.phase,
        currentPath: progress.currentPath ?? undefined,
        detail: progress.detail,
        error: failed ? progress.detail : undefined,
      });
      setExtractionRunning(
        Object.values(useAnalysisStore.getState().extractionProgress).some((item) => item.status === 'running'),
      );
    };
    const flush = () => {
      flushTimer = undefined;
      pending.forEach((progress, category) => applyProgress(category, progress));
      pending.clear();
    };
    const unsubscribe = subscribeToEvent<AnalysisExtractionProgress>('analysis-extraction-progress', (event) => {
      const progress = event.payload;
      const category = progress.category;
      if (
        progress.caseId !== currentCase.data?.id ||
        progress.dataSourceId !== selectedDataSource?.id ||
        !isExtractionCategory(category)
      ) {
        return;
      }
      if (progress.phase === 'completed' || progress.phase === 'failed') {
        if (flushTimer !== undefined) {
          clearTimeout(flushTimer);
        }
        flush();
        applyProgress(category, progress);
        return;
      }
      pending.set(category, progress);
      flushTimer ??= setTimeout(flush, 150);
    });
    return () => {
      if (flushTimer !== undefined) {
        clearTimeout(flushTimer);
      }
      unsubscribe();
    };
  }, [currentCase.data?.id, selectedDataSource?.id, updateExtractionProgress, setExtractionRunning]);

  async function refresh() {
    try {
      if (selectedPlatform === 'android') {
        await Promise.all([androidDeviceInfo.refetch(), androidPackages.refetch()]);
      } else {
        await refreshAnalysisQueries(
          selectedPlatform,
          [
            systemInfo.refetch,
            evidenceSummary.refetch,
            registrySummary.refetch,
            registryStructured.refetch,
            browserSummary.refetch,
            emailSummary.refetch,
            eventLogSummary.refetch,
            classificationBoard.refetch,
            pluginModulesQuery.refetch,
          ],
          [linuxSummary.refetch, pluginModulesQuery.refetch],
        );
      }
      setAnalysisRefreshError(undefined);
    } catch (error) {
      setAnalysisRefreshError(error);
    }
  }

  function selectPluginModule(pluginId: string) {
    setActivePluginId(pluginId);
    if (selectedPlatform === 'windows') {
      setActiveTab('plugin');
    } else if (selectedPlatform === 'linux') {
      setActiveLinuxTab('plugin');
    }
  }

  function selectDataSource(id: string) {
    if (id === selectedDataSourceId || analysisMutationPending || sourceEpoch.isBusy) {
      return;
    }
    const nextSource = readyDataSources.find((source) => source.id === id);
    if (!nextSource) {
      return;
    }
    const nextContextKey = analysisSourceContextKey(currentCase.data?.id, nextSource);
    sourceEpoch.sync(nextContextKey);
    resetExtractionProgress();
    resetSummaryMutation();
    setExtractionRunning(false);
    setSelectedDataSourceId(id);
  }

  async function downloadSummary() {
    if (!currentCase.data || !selectedDataSource || selectedDataSource.platform !== 'windows') {
      return;
    }
    const operation = sourceEpoch.begin(selectedSourceContextKey);
    if (!operation) {
      return;
    }
    try {
      const report = await summaryMutation.mutateAsync({
        caseId: currentCase.data.id,
        format: ReportFormat.HTML,
        scope: DEFAULT_REPORT_SCOPE,
        dataSourceId: selectedDataSource.id,
      });
      if (!sourceEpoch.isCurrent(operation)) {
        return;
      }
      await saveReportMutation.mutateAsync({ caseId: currentCase.data.id, report });
    } finally {
      sourceEpoch.finish(operation);
    }
  }

  return {
    hasCase,
    currentCaseIsSuccess: currentCase.isSuccess,
    loading,
    readyDataSources,
    selectedDataSourceId,
    selectedSourceResult: selectedDataSource?.result,
    selectedPlatform,
    analysisMutationPending,
    labeledExtractionProgress,
    windowsNodeCounts,
    linuxNodeCounts,
    activeTab,
    activeLinuxTab,
    activeAndroidTab,
    extractionRunning,
    artifactsCapabilityState: artifactsCapability?.state,
    artifactsCapabilityProgress: artifactsCapability?.progress,
    artifactsCapabilityDetail: artifactsCapability?.detail,
    platformFactsCapabilityState: platformFactsCapability?.state,
    windowsError,
    linuxError,
    androidError,
    systemInfo,
    evidenceSummary,
    registrySummary,
    registryStructured: registryStructured.data,
    browserSummary,
    emailSummary,
    eventLogSummary,
    eventLogView,
    eventLogLoadContextKey: selectedSourceContextKey ?? '',
    classificationBoard,
    summaryPending: summaryMutation.isPending || saveReportMutation.isPending,
    linuxSummary: linuxSummary.data,
    linuxSummaryLoading: linuxSummary.isLoading,
    linuxSummaryHasMore: Boolean(linuxSummary.hasNextPage),
    linuxSummaryLoadingMore: linuxSummary.isFetchingNextPage,
    linuxSummaryLoadMoreFailed: linuxSummary.isFetchNextPageError,
    linuxSummaryLoadStateKey: linuxSummary.dataUpdatedAt,
    linuxLoadContextKey: selectedSourceContextKey ?? '',
    loadMoreLinuxSummary: () => {
      void linuxSummary.fetchNextPage();
    },
    retryLinuxSummaryLoad: () => linuxSummary.refetch(),
    androidDeviceInfo: androidDeviceInfo.data,
    androidPackages: androidPackages.data,
    androidLoading: androidDeviceInfo.isLoading || androidPackages.isLoading,
    androidPackagesHasMore: Boolean(androidPackages.hasNextPage),
    androidPackagesLoadingMore: androidPackages.isFetchingNextPage,
    loadMoreAndroidPackages: () => {
      void androidPackages.fetchNextPage();
    },
    recoveryModel: deletedRecovery,
    pluginModules: pluginModulesQuery.data ?? [],
    activePluginId,
    selectPluginModule,
    refresh,
    selectDataSource,
    setActiveTab,
    setActiveLinuxTab,
    setActiveAndroidTab,
    setEventLogView,
    downloadSummary,
  };
}

export type AnalysisWorkspaceModel = ReturnType<typeof useAnalysisWorkspaceModel>;
