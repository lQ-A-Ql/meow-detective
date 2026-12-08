import { createElement } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { create } from '@bufbuild/protobuf';
import { FileClassificationBoardSchema } from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import type {
  LinuxArtifactSummary,
  PluginArtifactEntry,
  PluginModule,
  PluginFamilyEntries,
  RegistryStructuredSummary,
} from '@/types/models';

const mocks = vi.hoisted(() => ({
  useCurrentCase: vi.fn(),
  getSystemInfo: vi.fn(),
  getFileClassificationBoard: vi.fn(),
  getEvidenceClassificationSummary: vi.fn(),
  runPluginExtraction: vi.fn(),
  getRegistryExtractionSummary: vi.fn(),
  getRegistryStructuredSummary: vi.fn(),
  getBrowserHistorySummary: vi.fn(),
  getEmailExtractionSummary: vi.fn(),
  getEvtxEventSummary: vi.fn(),
  getLinuxArtifactSummary: vi.fn(),
  listPluginModules: vi.fn(),
  getPluginFamilyEntries: vi.fn(),
  getCaseOverviewSnapshot: vi.fn(),
}));

vi.mock('@/features/case/hooks', () => ({
  useCurrentCase: mocks.useCurrentCase,
}));

vi.mock('@/lib/api/analysis', () => ({
  getSystemInfo: mocks.getSystemInfo,
  getFileClassificationBoard: mocks.getFileClassificationBoard,
  getEvidenceClassificationSummary: mocks.getEvidenceClassificationSummary,
  runPluginExtraction: mocks.runPluginExtraction,
  getRegistryExtractionSummary: mocks.getRegistryExtractionSummary,
  getRegistryStructuredSummary: mocks.getRegistryStructuredSummary,
  getBrowserHistorySummary: mocks.getBrowserHistorySummary,
  getEmailExtractionSummary: mocks.getEmailExtractionSummary,
  getEvtxEventSummary: mocks.getEvtxEventSummary,
  getLinuxArtifactSummary: mocks.getLinuxArtifactSummary,
  listPluginModules: mocks.listPluginModules,
  getPluginFamilyEntries: mocks.getPluginFamilyEntries,
  getCaseOverviewSnapshot: mocks.getCaseOverviewSnapshot,
}));

import {
  useFileClassificationBoard,
  useAnalysisSystemInfo,
  useBrowserHistorySummary,
  useCaseOverviewSnapshot,
  useEmailExtractionSummary,
  useEvtxEventSummary,
  useEvidenceClassificationSummary,
  useLinuxArtifactSummary,
  usePluginFamilyEntries,
  usePluginModules,
  useRegistryExtractionSummary,
  useRegistryStructuredSummary,
  useRunPluginExtraction,
} from '@/features/analysis/hooks';

function createQueryClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
}

function createWrapper(queryClient = createQueryClient()) {
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return createElement(QueryClientProvider, { client: queryClient }, children);
  };
}

const windowsSource = { id: 'ds-windows', platform: 'windows' } as const;
const linuxSource = { id: 'ds-linux', platform: 'linux' } as const;

function linuxSummaryFixture(overrides: Partial<LinuxArtifactSummary> = {}): LinuxArtifactSummary {
  return {
    status: 'notFound',
    journalCount: 0n,
    textLogCount: 0n,
    loginCount: 0n,
    bashCommandCount: 0n,
    aptEventCount: 0n,
    cronJobCount: 0n,
    sudoEventCount: 0n,
    systemConfigCount: 0n,
    webSiteCount: 0n,
    webAccessLogCount: 0n,
    webErrorLogCount: 0n,
    webFindingCount: 0n,
    mysqlConfigCount: 0n,
    mysqlLogCount: 0n,
    mysqlFindingCount: 0n,
    totalCount: 0n,
    truncated: false,
    coverageRatio: 0,
    journalEntries: [],
    loginRecords: [],
    bashCommands: [],
    aptEvents: [],
    cronJobs: [],
    sudoEvents: [],
    systemConfigs: [],
    webSites: [],
    webAccessLogs: [],
    webErrorLogs: [],
    webFindings: [],
    mysqlConfigs: [],
    mysqlLogs: [],
    mysqlFindings: [],
    generatedAt: '2026-06-01T10:16:00Z',
    warnings: [],
    coverageNotes: [],
    ...overrides,
  };
}

describe('analysis hooks', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getSystemInfo.mockResolvedValue({
      networkAdapters: [],
      bootHistory: [],
      status: 'notParsed',
      warnings: [],
      provenance: [],
      fieldProvenance: [],
    });
    mocks.getFileClassificationBoard.mockResolvedValue(
      create(FileClassificationBoardSchema, {
        status: 'parsed',
        generatedAt: '2026-06-01T10:00:00Z',
        totalFiles: 0n,
        totalSize: 0n,
        magicClassifiedCount: 0n,
        metadataClassifiedCount: 0n,
        groups: [],
        warnings: [],
      }),
    );
    mocks.getCaseOverviewSnapshot.mockResolvedValue({
      generatedAt: '2026-08-02T00:00:00Z',
      dataSources: [],
      timelineEventCount: 0n,
      artifactFamilyCounts: [],
      correlationStatistics: {
        nodeCount: 0,
        edgeCount: 0,
        clusterCount: 0,
        leadCount: 0,
        familyCoverage: [],
      },
      platformCoverage: {
        windowsArtifactFamilies: 0,
        linuxArtifactFamilies: 0,
        crossPlatformArtifactFamilies: 0,
        unknownArtifactFamilies: 0,
        totalFamilies: 0,
        windowsFamilies: [],
        linuxFamilies: [],
        crossPlatformFamilies: [],
        unknownFamilies: [],
      },
      batchStatus: { activeJobs: 0, completedJobs: 0, failedJobs: 0, queuedJobs: 0, totalJobs: 0 },
    });
    mocks.getEvidenceClassificationSummary.mockResolvedValue({
      status: 'notFound',
      categories: [],
      generatedAt: '2026-06-01T10:00:00Z',
      warnings: [],
      totals: {
        categoryCount: 0n,
        candidateFileCount: 0n,
        totalSize: 0n,
        artifactCount: 0n,
      },
    });
    mocks.runPluginExtraction.mockResolvedValue({
      status: 'parsed',
      scannedCount: 3n,
      checkpointHitCount: 0n,
      artifactCount: 2n,
      timelineEventCount: 1n,
      sections: [
        {
          key: 'PluginArtifacts',
          label: 'Plugin artifacts',
          status: 'parsed',
          scannedCount: 3n,
          artifactCount: 2n,
          timelineEventCount: 1n,
          warnings: [],
        },
      ],
      diagnosticCounts: {
        capabilityLimits: 0n,
        corruptInputs: 0n,
        readFailures: 0n,
        recoveredInputs: 0n,
        emptyInputs: 0n,
      },
      generatedAt: '2026-06-01T10:15:00Z',
      warnings: [],
    });
    mocks.getRegistryExtractionSummary.mockResolvedValue({
      status: 'parsed',
      total: 0n,
      values: [],
      generatedAt: '2026-06-01T10:10:00Z',
      warnings: [],
    });
    mocks.getRegistryStructuredSummary.mockResolvedValue(registryStructuredFixture());
    mocks.getBrowserHistorySummary.mockResolvedValue({
      status: 'parsed',
      visitTotal: 0n,
      downloadTotal: 0n,
      cookieTotal: 0n,
      sessionTotal: 0n,
      passwordTotal: 0n,
      extensionTotal: 0n,
      visits: [],
      downloads: [],
      cookies: [],
      sessions: [],
      passwords: [],
      extensions: [],
      generatedAt: '2026-06-01T10:12:00Z',
      warnings: [],
    });
    mocks.getEmailExtractionSummary.mockResolvedValue({
      status: 'parsed',
      total: 0n,
      messages: [],
      accounts: [],
      generatedAt: '2026-06-01T10:14:00Z',
      warnings: [],
    });
    mocks.getEvtxEventSummary.mockResolvedValue({
      status: 'notFound',
      pageTotal: 0n,
      bootShutdownCount: 0n,
      logonLogoffCount: 0n,
      privilegeEscalationCount: 0n,
      processExecutionCount: 0n,
      accountManagementCount: 0n,
      scheduledTaskCount: 0n,
      applicationCrashCount: 0n,
      softwareInstallationCount: 0n,
      otherCount: 0n,
      totalCount: 0n,
      bootEvents: [],
      securityEvents: [],
      applicationEvents: [],
      generatedAt: '2026-06-01T10:14:00Z',
      warnings: [],
    });
    mocks.getLinuxArtifactSummary.mockResolvedValue(linuxSummaryFixture());
    mocks.listPluginModules.mockResolvedValue([pluginModuleFixture()]);
    mocks.getPluginFamilyEntries.mockResolvedValue(pluginFamilyPageFixture());
  });

  it('does not call analysis APIs without an active case', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: null,
    });

    const { result } = renderHook(() => useAnalysisSystemInfo(windowsSource), { wrapper: createWrapper() });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.getSystemInfo).not.toHaveBeenCalled();
  });

  it('does not call source-bound analysis APIs without a selected data source', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const { result } = renderHook(() => useAnalysisSystemInfo(), { wrapper: createWrapper() });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.getSystemInfo).not.toHaveBeenCalled();
  });

  it('loads system info when current case exists', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const { result } = renderHook(() => useAnalysisSystemInfo(windowsSource), { wrapper: createWrapper() });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getSystemInfo).toHaveBeenCalledWith('case-1', 'ds-windows');
  });

  it('passes magic read limit to classification board API', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const { result } = renderHook(() => useFileClassificationBoard(windowsSource, 250), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getFileClassificationBoard).toHaveBeenCalledWith('ds-windows', 250);
  });

  it('loads registry, browser and email extraction summaries with paging defaults', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const wrapper = createWrapper();
    const registry = renderHook(() => useRegistryExtractionSummary({ source: windowsSource }), { wrapper });
    const browser = renderHook(() => useBrowserHistorySummary({ source: windowsSource, limit: 50 }), { wrapper });
    const email = renderHook(() => useEmailExtractionSummary({ source: windowsSource, offset: 10n, limit: 25 }), {
      wrapper,
    });

    await waitFor(() => expect(registry.result.current.isSuccess).toBe(true));
    await waitFor(() => expect(browser.result.current.isSuccess).toBe(true));
    await waitFor(() => expect(email.result.current.isSuccess).toBe(true));

    expect(mocks.getRegistryExtractionSummary).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-windows',
      offset: 0n,
      limit: 200,
    });
    expect(mocks.getBrowserHistorySummary).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-windows',
      offset: 0n,
      limit: 50,
    });
    expect(mocks.getEmailExtractionSummary).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-windows',
      offset: 10n,
      limit: 25,
    });
  });

  it('keeps every Windows query idle for a persisted Linux data source', () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const { result } = renderHook(
      () => ({
        system: useAnalysisSystemInfo(linuxSource),
        evidence: useEvidenceClassificationSummary(linuxSource),
        registry: useRegistryExtractionSummary({ source: linuxSource }),
        registryStructured: useRegistryStructuredSummary(linuxSource),
        browser: useBrowserHistorySummary({ source: linuxSource }),
        email: useEmailExtractionSummary({ source: linuxSource }),
        eventLogs: useEvtxEventSummary({ source: linuxSource }),
        classificationBoard: useFileClassificationBoard(linuxSource),
      }),
      { wrapper: createWrapper() },
    );

    expect(Object.values(result.current).every((query) => query.fetchStatus === 'idle')).toBe(true);
    expect(mocks.getSystemInfo).not.toHaveBeenCalled();
    expect(mocks.getEvidenceClassificationSummary).not.toHaveBeenCalled();
    expect(mocks.getRegistryExtractionSummary).not.toHaveBeenCalled();
    expect(mocks.getRegistryStructuredSummary).not.toHaveBeenCalled();
    expect(mocks.getBrowserHistorySummary).not.toHaveBeenCalled();
    expect(mocks.getEmailExtractionSummary).not.toHaveBeenCalled();
    expect(mocks.getEvtxEventSummary).not.toHaveBeenCalled();
    expect(mocks.getFileClassificationBoard).not.toHaveBeenCalled();
  });

  it('keeps adjacent uint64 page offsets distinct in query keys and unchanged in requests', async () => {
    mocks.useCurrentCase.mockReturnValue({ isSuccess: true, data: { id: 'case-1' } });
    const client = createQueryClient();
    const first = 9_007_199_254_740_993n;
    const { result, rerender } = renderHook(
      ({ offset }) => ({
        registry: useRegistryExtractionSummary({ source: windowsSource, offset }),
        browser: useBrowserHistorySummary({ source: windowsSource, offset }),
        email: useEmailExtractionSummary({ source: windowsSource, offset }),
      }),
      { initialProps: { offset: first }, wrapper: createWrapper(client) },
    );
    await waitFor(() => expect(Object.values(result.current).every((query) => query.isSuccess)).toBe(true));
    rerender({ offset: first + 1n });
    await waitFor(() => expect(Object.values(result.current).every((query) => query.isSuccess)).toBe(true));

    for (const name of ['registry-extraction', 'browser-history', 'email-extraction']) {
      const keys = client
        .getQueryCache()
        .findAll({ queryKey: ['analysis', name] })
        .map((query) => query.queryKey);
      expect(keys).toHaveLength(2);
      expect(keys[0]).toContain(first.toString());
      expect(keys[1]).toContain((first + 1n).toString());
    }
    for (const api of [
      mocks.getRegistryExtractionSummary,
      mocks.getBrowserHistorySummary,
      mocks.getEmailExtractionSummary,
    ]) {
      expect(api).toHaveBeenNthCalledWith(1, expect.objectContaining({ offset: first }));
      expect(api).toHaveBeenNthCalledWith(2, expect.objectContaining({ offset: first + 1n }));
    }
  });

  it('loads EVTX records in bounded view-specific pages', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });
    mocks.getEvtxEventSummary.mockResolvedValueOnce({
      status: 'parsed',
      pageTotal: 1n,
      bootShutdownCount: 0n,
      logonLogoffCount: 0n,
      privilegeEscalationCount: 0n,
      processExecutionCount: 1n,
      accountManagementCount: 0n,
      scheduledTaskCount: 0n,
      applicationCrashCount: 0n,
      softwareInstallationCount: 0n,
      otherCount: 0n,
      totalCount: 1n,
      bootEvents: [],
      securityEvents: [
        {
          timestamp: '2026-07-22T00:00:00Z',
          eventId: 4688,
          recordId: 1n,
          kind: 'processCreated',
          sourcePath: 'Security.evtx',
          details: {},
        },
      ],
      applicationEvents: [],
      generatedAt: '2026-07-22T00:00:00Z',
      warnings: [],
    });

    const { result } = renderHook(() => useEvtxEventSummary({ source: windowsSource, view: 'process' }), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getEvtxEventSummary).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-windows',
      view: 'process',
      offset: 0n,
      limit: 500,
    });
    expect(result.current.data?.securityEvents).toHaveLength(1);
    expect(result.current.hasNextPage).toBe(false);
  });

  it('keeps the Linux query idle for a persisted Windows data source', () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const { result } = renderHook(() => useLinuxArtifactSummary({ source: windowsSource }), {
      wrapper: createWrapper(),
    });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.getLinuxArtifactSummary).not.toHaveBeenCalled();
  });

  it('loads the Linux summary only for a persisted Linux data source', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const { result } = renderHook(() => useLinuxArtifactSummary({ source: linuxSource }), { wrapper: createWrapper() });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getLinuxArtifactSummary).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-linux',
      offset: 0n,
      limit: 200,
    });
  });

  it('merges Linux summary pages until every family is fully loaded', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });
    const entry = (id: string) => ({
      artifactId: id,
      fileId: 'file-1',
      sourcePath: '/var/log/journal/x.journal',
      message: id,
      logKind: 'journald',
    });
    mocks.getLinuxArtifactSummary
      .mockResolvedValueOnce(
        linuxSummaryFixture({
          status: 'parsed',
          journalCount: 2n,
          totalCount: 2n,
          journalEntries: [entry('j-1')],
        }),
      )
      .mockResolvedValueOnce(
        linuxSummaryFixture({
          status: 'parsed',
          journalCount: 2n,
          totalCount: 2n,
          journalEntries: [entry('j-2')],
        }),
      );

    const { result } = renderHook(() => useLinuxArtifactSummary({ source: linuxSource }), { wrapper: createWrapper() });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.data?.journalEntries).toHaveLength(1);
    expect(result.current.hasNextPage).toBe(true);

    await result.current.fetchNextPage();

    await waitFor(() => expect(result.current.data?.journalEntries).toHaveLength(2));
    expect(mocks.getLinuxArtifactSummary).toHaveBeenLastCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-linux',
      offset: 200n,
      limit: 200,
    });
    expect(result.current.hasNextPage).toBe(false);
  });

  it('runs plugin extraction for the selected data source', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });

    const queryClient = createQueryClient();
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
    const { result } = renderHook(() => useRunPluginExtraction(), {
      wrapper: createWrapper(queryClient),
    });

    await result.current.mutateAsync({
      dataSourceId: 'ds-1',
    });

    expect(mocks.runPluginExtraction).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-1',
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: ['analysis', 'case-overview', 'case-1'],
      refetchType: 'active',
    });
  });

  it('loads the case overview only when an active case exists', async () => {
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-overview' },
    });

    const { result } = renderHook(() => useCaseOverviewSnapshot(), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getCaseOverviewSnapshot).toHaveBeenCalledTimes(1);
  });
});

function registryStructuredFixture(): RegistryStructuredSummary {
  return {
    hiveOverviews: [],
    hardwareDevices: [],
    samUsers: [],
    userAssistEntries: [],
    networkAdapters: [],
    networkProfiles: [],
    installedSoftware: [],
    usbDevices: [],
    mountedDevices: [],
    systemServices: [],
    shutdownTimes: [],
    shimcacheEntries: [],
    runKeys: [],
    openSaveMru: [],
    lastVisitedMru: [],
    runMru: [],
    shellbagEntries: [],
    muicacheEntries: [],
    amcacheApplications: [],
    amcacheApplicationFiles: [],
    lsaPackages: [],
    appcompatLayers: [],
    securityPolicies: [],
    lsaSecrets: [],
    cachedCredentials: [],
    status: 'notFound',
    generatedAt: '2026-06-01T10:00:00Z',
    warnings: [],
  };
}

function pluginEntryFixture(artifactId: string, attrs: Record<string, unknown> = {}): PluginArtifactEntry {
  return {
    artifactId,
    fileId: 'file-1',
    sourcePath: 'C:/Windows/Prefetch/APP.PF',
    title: `title-${artifactId}`,
    summary: `summary-${artifactId}`,
    attrs,
    createdAt: '2026-08-01T00:00:00Z',
  };
}

function pluginModuleFixture(): PluginModule {
  return {
    pluginId: 'plugin-prefetch',
    displayName: 'Prefetch Plugin',
    pluginVersion: '1.0.0',
    evidencePlatform: 'windows',
    families: [{ family: 'ProgramExecution', count: 2n }],
    totalCount: 2n,
    warnings: [],
  };
}

function pluginFamilyPageFixture(overrides: Partial<PluginFamilyEntries> = {}): PluginFamilyEntries {
  return {
    pluginId: 'plugin-prefetch',
    family: 'ProgramExecution',
    totalCount: 0n,
    truncated: false,
    entries: [],
    ...overrides,
  };
}

describe('plugin analysis hooks', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.useCurrentCase.mockReturnValue({
      isSuccess: true,
      data: { id: 'case-1' },
    });
    mocks.listPluginModules.mockResolvedValue([pluginModuleFixture()]);
    mocks.getPluginFamilyEntries.mockResolvedValue(pluginFamilyPageFixture());
  });

  it('loads plugin modules for a persisted data source', async () => {
    const { result } = renderHook(() => usePluginModules(windowsSource), { wrapper: createWrapper() });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.listPluginModules).toHaveBeenCalledWith('case-1', 'ds-windows');
    expect(result.current.data?.[0]?.pluginId).toBe('plugin-prefetch');
  });

  it('keeps the plugin module query idle without a selected data source', () => {
    const { result } = renderHook(() => usePluginModules(), { wrapper: createWrapper() });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.listPluginModules).not.toHaveBeenCalled();
  });

  it('pages plugin family entries until the family is fully loaded', async () => {
    mocks.getPluginFamilyEntries
      .mockResolvedValueOnce(
        pluginFamilyPageFixture({
          totalCount: 2n,
          entries: [pluginEntryFixture('a1')],
        }),
      )
      .mockResolvedValueOnce(
        pluginFamilyPageFixture({
          totalCount: 2n,
          entries: [pluginEntryFixture('a2')],
        }),
      );

    const { result } = renderHook(
      () =>
        usePluginFamilyEntries({
          dataSourceId: 'ds-windows',
          pluginId: 'plugin-prefetch',
          family: 'ProgramExecution',
          limit: 1,
        }),
      { wrapper: createWrapper() },
    );

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.hasNextPage).toBe(true);

    await result.current.fetchNextPage();

    await waitFor(() => expect(result.current.data?.entries.length).toBe(2));
    expect(mocks.getPluginFamilyEntries).toHaveBeenLastCalledWith({
      caseId: 'case-1',
      dataSourceId: 'ds-windows',
      pluginId: 'plugin-prefetch',
      family: 'ProgramExecution',
      offset: 1n,
      limit: 1,
    });
    expect(result.current.hasNextPage).toBe(false);
  });

  it('keeps plugin family entries idle without plugin or family selection', () => {
    const { result } = renderHook(() => usePluginFamilyEntries({ dataSourceId: 'ds-windows' }), {
      wrapper: createWrapper(),
    });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.getPluginFamilyEntries).not.toHaveBeenCalled();
  });
});
