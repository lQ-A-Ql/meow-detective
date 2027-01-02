import { createElement } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DataAnalysis } from '@/app/pages/DataAnalysis';
import { CAPABILITY_MATRIX_QUERY_KEY } from '@/features/capability/hooks';
import { useAnalysisStore } from '@/stores/analysis-store';
import type { CapabilityMatrix, DataSourceSummary, LinuxArtifactSummary } from '@/types/models';
import i18n from '@/i18n';
import { create } from '@bufbuild/protobuf';
import { CapabilityKind, CapabilityState, CapabilityMatrixSchema } from '@/gen/proto/meow/capability/v1/capability_pb';
import { FileClassificationBoardSchema } from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import { fileReferenceMessage } from '../../support/file-reference-message';

const mocks = vi.hoisted(() => ({
  currentCase: vi.fn(),
  dataSources: vi.fn(),
  systemInfo: vi.fn(),
  evidenceSummary: vi.fn(),
  registrySummary: vi.fn(),
  registryStructured: vi.fn(),
  browserSummary: vi.fn(),
  emailSummary: vi.fn(),
  eventLogSummary: vi.fn(),
  linuxSummary: vi.fn(),
  androidDeviceInfo: vi.fn(),
  androidPackageSummary: vi.fn(),
  pluginModules: vi.fn(),
  classifications: vi.fn(),
}));

vi.mock('@/lib/query/case-session', () => ({
  useCurrentCase: mocks.currentCase,
  useDataSources: mocks.dataSources,
}));

vi.mock('@/features/analysis/hooks', () => ({
  useAnalysisSystemInfo: mocks.systemInfo,
  useEvidenceClassificationSummary: mocks.evidenceSummary,
  useRegistryExtractionSummary: mocks.registrySummary,
  useRegistryStructuredSummary: mocks.registryStructured,
  useBrowserHistorySummary: mocks.browserSummary,
  useEmailExtractionSummary: mocks.emailSummary,
  useEvtxEventSummary: mocks.eventLogSummary,
  useLinuxArtifactSummary: mocks.linuxSummary,
  useAndroidDeviceInfo: mocks.androidDeviceInfo,
  useAndroidPackageSummary: mocks.androidPackageSummary,
  usePluginModules: mocks.pluginModules,
  useFileClassificationBoard: mocks.classifications,
}));

function renderPage() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  queryClient.setQueryData<CapabilityMatrix>(
    [...CAPABILITY_MATRIX_QUERY_KEY, 'case-1'],
    create(CapabilityMatrixSchema, {
      sources: [windowsDataSource, linuxDataSource].map((source) => ({
        dataSourceId: source.id,
        capability: CapabilityKind.CATALOG,
        state: CapabilityState.READY,
        revision: 1n,
        derived: false,
        updatedAt: source.importedAt,
      })),
    }),
  );
  return render(createElement(QueryClientProvider, { client: queryClient }, createElement(DataAnalysis)));
}

function queryState(overrides: Record<string, unknown> = {}) {
  return {
    data: undefined,
    error: null,
    isLoading: false,
    isSuccess: true,
    refetch: vi.fn(),
    ...overrides,
  };
}

const emptyLinuxSummary: LinuxArtifactSummary = {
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
  coverageNotes: [],
  warnings: [],
  generatedAt: '2026-06-01T10:14:00Z',
};

const windowsDataSource: DataSourceSummary = {
  id: 'ds-win',
  name: 'Windows Evidence',
  kind: 'e01',
  sourcePath: 'E:\\cases\\windows.E01',
  importedAt: '2026-06-01T10:00:00Z',
  platform: 'windows',
  importState: 'ready',
  warnings: [],
  linuxRootMounts: [],
  partitions: [
    {
      index: 0,
      name: 'C:',
      kindLabel: 'Basic data partition',
      status: 'supported',
      offset: 0n,
      length: 1024n,
      filesystem: 'NTFS',
    },
  ],
};

const linuxDataSource: DataSourceSummary = {
  id: 'ds-linux',
  name: 'Linux Server',
  kind: 'e01',
  sourcePath: 'E:\\cases\\linux.E01',
  importedAt: '2026-06-02T10:00:00Z',
  platform: 'linux',
  importState: 'ready',
  warnings: [],
  linuxRootMounts: [],
  partitions: [
    {
      index: 1,
      name: 'root',
      kindLabel: 'Linux LVM root',
      status: 'supported',
      offset: 0n,
      length: 2048n,
      filesystem: 'XFS',
    },
  ],
};

describe('DataAnalysis page', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAnalysisStore.getState().reset();
    mocks.currentCase.mockReturnValue(
      queryState({
        data: { id: 'case-1', name: 'Case 1' },
      }),
    );
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [windowsDataSource],
      }),
    );
    mocks.systemInfo.mockReturnValue(
      queryState({
        data: {
          computerName: 'BETA-LAB',
          osVersion: 'Windows Evidence Edition 24H2',
          buildNumber: '26000',
          networkAdapters: [],
          bootHistory: [
            {
              timestamp: '2026-06-01T08:15:00Z',
              bootType: 'eventLogStarted',
              source: 'Windows/System32/winevt/Logs/System.evtx',
              eventId: 6005,
              recordId: 42n,
              details: {},
              note: 'EventLog 6005 candidate; indicates the Event Log service started, not a direct boot assertion.',
              provenance: {
                dataSourceId: 'ds-1',
                artifactPath: 'Windows/System32/winevt/Logs/System.evtx',
                parser: 'evtx.boot_shutdown',
                parsedAt: '2026-06-01T10:00:00Z',
                status: 'parsed',
                warnings: [],
              },
            },
          ],
          status: 'parsed',
          warnings: ['开关机历史来自 EVTX EventLog/User32 candidate events。'],
          provenance: [
            {
              dataSourceId: 'ds-1',
              artifactPath: 'Windows/System32/config/SYSTEM',
              parser: 'registry.system',
              parsedAt: '2026-06-01T10:00:00Z',
              status: 'parsed',
              warnings: [],
            },
            {
              dataSourceId: 'ds-1',
              artifactPath: 'Windows/System32/config/SOFTWARE',
              parser: 'registry.software',
              parsedAt: '2026-06-01T10:00:00Z',
              status: 'parsed',
              warnings: [],
            },
          ],
          fieldProvenance: [
            {
              field: 'computerName',
              valueName: 'ComputerName',
              keyPath: 'ControlSet001\\Control\\ComputerName\\ComputerName',
              hivePath: 'Windows/System32/config/SYSTEM',
              parser: 'registry.system',
            },
            {
              field: 'osVersion',
              valueName: 'ProductName',
              keyPath: 'Microsoft\\Windows NT\\CurrentVersion',
              hivePath: 'Windows/System32/config/SOFTWARE',
              parser: 'registry.software',
            },
          ],
        },
      }),
    );
    mocks.evidenceSummary.mockReturnValue(
      queryState({
        data: {
          status: 'candidateFound',
          generatedAt: '2026-06-01T10:00:00Z',
          warnings: [],
          totals: {
            categoryCount: 3n,
            candidateFileCount: 4n,
            totalSize: 8192n,
            artifactCount: 1n,
          },
          categories: [
            {
              category: 'SystemInformation',
              displayName: '系统信息',
              status: 'parsed',
              fileCount: 2n,
              totalSize: 4096n,
              artifactCount: 1n,
              confidence: 0.95,
              warnings: [],
              sources: [
                {
                  fileId: 'system',
                  path: 'Windows/System32/config/SYSTEM',
                  size: 2048n,
                  evidenceKind: 'registry_hive',
                  parser: 'registry.system_info',
                  status: 'parsed',
                  artifactCount: 1n,
                  warnings: [],
                },
              ],
              provenance: [],
            },
            {
              category: 'EventLogs',
              displayName: '事件日志',
              status: 'candidateFound',
              fileCount: 1n,
              totalSize: 4096n,
              artifactCount: 0n,
              confidence: 0.65,
              warnings: ['已发现候选文件；尚未运行证据分类解析。'],
              sources: [
                {
                  fileId: 'evtx',
                  path: 'Windows/System32/winevt/Logs/System.evtx',
                  size: 4096n,
                  evidenceKind: 'event_log',
                  parser: 'evtx.boot_shutdown',
                  status: 'candidateFound',
                  artifactCount: 0n,
                  warnings: [],
                },
              ],
              provenance: [],
            },
          ],
        },
      }),
    );
    mocks.registrySummary.mockReturnValue(
      queryState({
        data: {
          status: 'parsed',
          total: 2n,
          generatedAt: '2026-06-01T10:10:00Z',
          warnings: [],
          values: [
            {
              artifactId: 'reg-1',
              fileId: 'file-system',
              sourcePath: 'Windows/System32/config/SYSTEM',
              hivePath: 'SYSTEM',
              keyPath: 'ControlSet001\\Control\\ComputerName\\ComputerName',
              valueName: 'ComputerName',
              valueType: 'REG_SZ',
              data: 'BETA-LAB',
              parser: 'registry.key_values',
              createdAt: '2026-06-01T10:10:00Z',
            },
            {
              artifactId: 'reg-2',
              fileId: 'file-software',
              sourcePath: 'Windows/System32/config/SOFTWARE',
              hivePath: 'SOFTWARE',
              keyPath: 'Microsoft\\Windows NT\\CurrentVersion',
              valueName: 'ProductName',
              valueType: 'REG_SZ',
              data: 'Windows Evidence Edition 24H2',
              parser: 'registry.key_values',
              createdAt: '2026-06-01T10:10:00Z',
            },
          ],
        },
      }),
    );
    mocks.registryStructured.mockReturnValue(queryState());
    mocks.browserSummary.mockReturnValue(
      queryState({
        data: {
          status: 'parsed',
          visitTotal: 3n,
          downloadTotal: 1n,
          cookieTotal: 0n,
          sessionTotal: 0n,
          passwordTotal: 0n,
          extensionTotal: 0n,
          generatedAt: '2026-06-01T10:12:00Z',
          warnings: [],
          visits: [
            {
              artifactId: 'visit-1',
              fileId: 'file-chrome-history',
              sourcePath: 'Users/Admin/AppData/Local/Google/Chrome/User Data/Default/History',
              browser: 'Chrome',
              profile: 'Default',
              url: 'https://example.com/incident-playbook',
              title: 'Incident Response Playbook',
              visitTime: '2026-05-11T13:58:00Z',
              visitCount: 3n,
            },
            {
              artifactId: 'visit-2',
              fileId: 'file-edge-history',
              sourcePath: 'Users/Admin/AppData/Local/Microsoft/Edge/User Data/Profile 1/History',
              browser: 'Edge',
              profile: 'Profile 1',
              url: 'https://login.microsoftonline.com/',
              title: 'Sign in to your account',
              visitTime: '2026-05-11T14:02:10Z',
              visitCount: 2n,
            },
            {
              artifactId: 'visit-3',
              fileId: 'file-firefox-places',
              sourcePath: 'Users/Admin/AppData/Roaming/Mozilla/Firefox/Profiles/abcd.default/places.sqlite',
              browser: 'Firefox',
              profile: 'abcd.default',
              url: 'https://developer.mozilla.org/',
              title: 'MDN Web Docs',
              visitTime: '2026-05-11T14:08:40Z',
              visitCount: 1n,
            },
          ],
          downloads: [
            {
              artifactId: 'download-1',
              sourceProfile: 'Default',
              fileId: 'file-chrome-history',
              sourcePath: 'Users/Admin/AppData/Local/Google/Chrome/User Data/Default/History',
              browser: 'Chrome',
              profile: 'Default',
              url: 'https://example.com/tools/triage.zip',
              targetPath: 'C:/Users/Admin/Downloads/triage.zip',
              startTime: '2026-05-11T14:18:00Z',
              totalBytes: 7340032n,
            },
          ],
          cookies: [],
          sessions: [],
          passwords: [],
          extensions: [],
        },
      }),
    );
    mocks.emailSummary.mockReturnValue(
      queryState({
        data: {
          status: 'parsed',
          total: 2n,
          accounts: [],
          generatedAt: '2026-06-01T10:14:00Z',
          warnings: [],
          messages: [
            {
              artifactId: 'mail-1',
              fileId: 'file-mail-1',
              sourcePath: 'Users/Admin/Documents/incident-response.eml',
              sentAt: '2026-05-11T12:40:00Z',
              from: 'alice@example.com',
              to: ['dfir@example.com'],
              cc: ['lead@example.com'],
              bcc: ['hidden@example.com'],
              replyTo: 'reply@example.com',
              returnPath: '<alice@example.com>',
              subject: 'Initial triage notes',
              messageId: '<mock-incident-1@example.com>',
              inReplyTo: '<parent@example.com>',
              references: ['<parent@example.com>'],
              attachments: ['triage.csv'],
              attachmentDetails: [
                {
                  fileName: 'triage.csv',
                  size: 1024n,
                  mimeType: 'text/csv',
                  contentId: '<att-1>',
                },
              ],
              headers: [
                { name: 'From', value: 'alice@example.com' },
                { name: 'Subject', value: 'Initial triage notes' },
              ],
              bodyPreview: 'Please review the initial triage notes.',
              bodyPlain: 'Please review the initial triage notes.',
              bodyHtml: '<p>Please review the initial triage notes.</p>',
              xMailer: 'TestMailer/1.0',
              xOriginatingIp: '192.168.1.1',
              attachmentCount: 1n,
              isDeleted: false,
            },
            {
              artifactId: 'mail-2',
              fileId: 'file-mail-2',
              sourcePath: 'Users/Admin/Documents/forwarded-alert.emlx',
              sentAt: '2026-05-11T13:05:00Z',
              from: 'soc@example.com',
              to: ['admin@example.com'],
              cc: [],
              bcc: [],
              subject: 'Forwarded security alert',
              messageId: '<mock-alert-2@example.com>',
              references: [],
              attachments: [],
              attachmentDetails: [],
              headers: [],
              bodyPreview: 'Endpoint alert was forwarded from the SOC queue.',
              attachmentCount: 0n,
              isDeleted: false,
            },
          ],
        },
      }),
    );
    mocks.eventLogSummary.mockReturnValue(
      queryState({
        data: {
          status: 'parsed',
          pageTotal: 1n,
          bootShutdownCount: 1n,
          logonLogoffCount: 0n,
          privilegeEscalationCount: 0n,
          processExecutionCount: 0n,
          accountManagementCount: 0n,
          scheduledTaskCount: 0n,
          applicationCrashCount: 0n,
          softwareInstallationCount: 0n,
          otherCount: 0n,
          totalCount: 1n,
          bootEvents: [
            {
              eventId: 6005,
              kind: 'boot',
              timestamp: '2026-06-01T08:00:00Z',
              provider: 'EventLog',
              recordId: 1n,
              sourcePath: 'System.evtx',
              note: 'System started',
              details: {},
            },
          ],
          securityEvents: [],
          applicationEvents: [],
          warnings: [],
          generatedAt: '2026-06-01T10:14:00Z',
        },
      }),
    );
    mocks.linuxSummary.mockReturnValue(queryState({ data: emptyLinuxSummary }));
    mocks.androidDeviceInfo.mockReturnValue(
      queryState({
        data: {
          status: 'notParsed',
          facts: [],
          warnings: [],
        },
      }),
    );
    mocks.androidPackageSummary.mockReturnValue({
      ...queryState({
        data: {
          status: 'notParsed',
          totalCount: 0n,
          pageTotal: 0n,
          packages: [],
          warnings: [],
        },
      }),
      hasNextPage: false,
      isFetchingNextPage: false,
      fetchNextPage: vi.fn(),
    });
    mocks.classifications.mockReturnValue(
      queryState({
        data: create(FileClassificationBoardSchema, {
          status: 'parsed',
          generatedAt: '2026-06-01T10:14:00Z',
          totalFiles: 1n,
          totalSize: 4n,
          magicClassifiedCount: 1n,
          metadataClassifiedCount: 0n,
          warnings: [],
          groups: [
            {
              category: 'documents',
              displayName: '文档',
              fileCount: 1n,
              totalSize: 4n,
              subcategories: [
                {
                  name: 'PDF 文档',
                  fileCount: 1n,
                  totalSize: 4n,
                  truncated: false,
                  files: [
                    {
                      evidenceRef: fileReferenceMessage('file-1'),
                      name: 'doc.pdf',
                      path: '[P3]/Users/test/doc.pdf',
                      size: 4n,
                      magicType: 'PDF',
                      classificationSource: 'magic',
                    },
                  ],
                },
              ],
            },
          ],
        }),
      }),
    );
    mocks.pluginModules.mockReturnValue(queryState({ data: [] }));
  });

  it('shows empty state and does not render errors when no case is active', () => {
    mocks.currentCase.mockReturnValue(queryState({ data: null }));

    renderPage();

    expect(screen.getByText('请先创建或打开案件')).toBeDefined();
    expect(screen.queryByRole('button', { name: /加载演示案件/ })).toBeNull();
    expect(screen.queryByText('正在分析数据源...')).toBeNull();
  });

  it('only mounts the active tab content on initial render', () => {
    renderPage();

    expect(screen.getByLabelText('Windows Evidence / 系统信息')).toBeDefined();

    const panels = screen.queryAllByRole('tabpanel', { hidden: true });
    const activePanels = panels.filter((panel) => panel.getAttribute('data-state') === 'active');
    const inactivePanels = panels.filter((panel) => panel.getAttribute('data-state') === 'inactive');

    expect(activePanels.length).toBeGreaterThanOrEqual(1);
    expect(activePanels.some((panel) => panel.textContent?.includes('BETA-LAB'))).toBe(true);
    expect(inactivePanels.length).toBeGreaterThan(0);
    expect(inactivePanels.every((panel) => panel.textContent === '')).toBe(true);
  });

  it('renders the source tree and parsed registry facts with provenance', () => {
    renderPage();

    expect(screen.getByRole('complementary', { name: '数据源树' })).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 注册表')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 系统信息')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 证据分类')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 注册表')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 浏览器记录')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 邮件信息')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 事件日志')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 文件分类')).toBeDefined();
    expect(screen.getByLabelText('Windows Evidence / 报告')).toBeDefined();
    expect(screen.getAllByText('已解析').length).toBeGreaterThan(0);
    expect(screen.getAllByText('BETA-LAB').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Windows Evidence Edition 24H2').length).toBeGreaterThan(0);
    expect(screen.getAllByText('registry.system').length).toBeGreaterThan(0);
    expect(screen.getAllByText('registry.software').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Windows/System32/config/SYSTEM').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Windows/System32/config/SOFTWARE').length).toBeGreaterThan(0);
    expect(screen.getByText('字段级来源')).toBeDefined();
    expect(screen.getByText('computerName')).toBeDefined();
    expect(screen.getAllByText('ProductName').length).toBeGreaterThan(0);
    expect(screen.getByText('EventID 6005')).toBeDefined();
    expect(screen.getByText(/EventLog 6005 candidate/)).toBeDefined();
    expect(screen.getAllByText(/evtx\.boot_shutdown/).length).toBeGreaterThan(0);
    expect(screen.queryByText('FORENSICS-PC')).toBeNull();
    expect(screen.queryByText('Windows 10')).toBeNull();
  });

  it('collapses and expands an individual data source tree', () => {
    renderPage();

    const source = screen.getByLabelText('Windows Evidence');
    expect(source.getAttribute('aria-expanded')).toBe('true');
    fireEvent.click(source);
    expect(screen.queryByLabelText('Windows Evidence / 注册表')).toBeNull();
    expect(source.getAttribute('aria-expanded')).toBe('false');

    fireEvent.click(source);
    expect(screen.getByLabelText('Windows Evidence / 注册表')).toBeDefined();
    expect(source.getAttribute('aria-expanded')).toBe('true');
  });

  it('renders Linux artifacts as a separate platform view instead of a Windows tab', async () => {
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [windowsDataSource, linuxDataSource],
      }),
    );

    renderPage();
    fireEvent.click(screen.getByLabelText('Linux Server'));

    await waitFor(() => expect(screen.getByText('Linux 痕迹分析')).toBeDefined());
    expect(screen.getByLabelText('Linux Server / 概览')).toBeDefined();
    expect(screen.getByLabelText('Linux Server / 系统日志')).toBeDefined();
    expect(screen.getByLabelText('Linux Server / 登录记录')).toBeDefined();
    expect(screen.getByLabelText('Linux Server / 命令历史')).toBeDefined();
    expect(screen.getByLabelText('Linux Server / 软件包')).toBeDefined();
    expect(screen.getByLabelText('Linux Server / 定时任务')).toBeDefined();
    expect(screen.getByLabelText('Linux Server / Sudo')).toBeDefined();
    expect(screen.getByText('尚未从当前数据源发现或提取 Linux 痕迹。')).toBeDefined();

    fireEvent.click(screen.getByLabelText('Linux Server / 命令历史'));
    await waitFor(() => expect(screen.getByText('暂无 Shell 命令')).toBeDefined());
  });

  it.each([
    ['pending', { isLoading: true, isSuccess: false }, 'analysis.loading.linuxArtifacts'],
    ['unpublished', {}, 'linuxArtifacts.noSummary'],
  ])(
    'shows an explicit %s Linux summary state without presenting an empty result table',
    async (_state, query, key) => {
      mocks.dataSources.mockReturnValue(queryState({ data: [linuxDataSource] }));
      mocks.linuxSummary.mockReturnValue(queryState(query));
      renderPage();
      expect(await screen.findByText(i18n.t(key))).toBeInTheDocument();
      expect(screen.queryByText(i18n.t('linuxArtifacts.title'))).not.toBeInTheDocument();
      expect(screen.queryByText(i18n.t('linuxArtifacts.empty.overview.description'))).not.toBeInTheDocument();
      expect(screen.queryByRole('table')).not.toBeInTheDocument();
    },
  );

  it('shows only the initial Linux query error and can retry it', async () => {
    const retry = vi.fn().mockResolvedValue(undefined);
    const message = 'Could not read the published Linux summary';
    mocks.dataSources.mockReturnValue(queryState({ data: [linuxDataSource] }));
    mocks.linuxSummary.mockReturnValue(queryState({ error: new Error(message), isSuccess: false, refetch: retry }));
    renderPage();
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByText(i18n.t('linuxArtifacts.noSummary'))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t('linuxArtifacts.title'))).not.toBeInTheDocument();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: i18n.t('viewer.error.retry') }));
    await waitFor(() => expect(retry).toHaveBeenCalledOnce());
  });

  it('preserves loaded Linux text logs and page retry when the next page fails', async () => {
    const retry = vi.fn().mockResolvedValue(undefined);
    const message = 'Already loaded syslog entry';
    const nextPageError = 'Cannot read the next Linux summary page';
    mocks.dataSources.mockReturnValue(queryState({ data: [linuxDataSource] }));
    mocks.linuxSummary.mockReturnValue(
      queryState({
        data: {
          ...emptyLinuxSummary,
          status: 'partial',
          textLogCount: 2n,
          totalCount: 2n,
          journalEntries: [
            { artifactId: 'syslog-1', fileId: 'file-1', sourcePath: '/var/log/syslog', message, logKind: 'syslog' },
          ],
        },
        error: new Error(nextPageError),
        hasNextPage: true,
        isFetchNextPageError: true,
        refetch: retry,
      }),
    );
    renderPage();
    fireEvent.click(await screen.findByLabelText('Linux Server / 系统日志'));
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.getByText(nextPageError)).toBeInTheDocument();
    expect(screen.getByText(i18n.t('denseTable.loadMoreError'))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t('linuxArtifacts.noSummary'))).not.toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('table')).getByRole('button', { name: i18n.t('denseTable.retry') }));
    await waitFor(() => expect(retry).toHaveBeenCalledOnce());
  });

  it('places Linux summary counts on their source tree nodes', async () => {
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [windowsDataSource, linuxDataSource],
      }),
    );
    mocks.linuxSummary.mockReturnValue(
      queryState({
        data: {
          status: 'parsed',
          journalCount: 223n,
          textLogCount: 27n,
          loginCount: 143n,
          bashCommandCount: 50n,
          aptEventCount: 0n,
          cronJobCount: 0n,
          sudoEventCount: 0n,
          systemConfigCount: 2939n,
          webSiteCount: 1n,
          webAccessLogCount: 16n,
          webErrorLogCount: 0n,
          webFindingCount: 0n,
          mysqlConfigCount: 1n,
          mysqlLogCount: 474n,
          mysqlFindingCount: 0n,
          totalCount: 31232n,
          truncated: false,
          coverageRatio: 1,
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
          coverageNotes: [],
          warnings: [],
          generatedAt: '2026-07-20T03:09:47Z',
        },
      }),
    );

    renderPage();
    fireEvent.click(screen.getByLabelText('Linux Server'));

    await waitFor(() => expect(screen.getByText('概览(31232)')).toBeDefined());
    // Journal badge matches the journal table content: journald + text-log fallback rows.
    expect(screen.getByText('系统日志(250)')).toBeDefined();
    expect(screen.queryByText('31232')).toBeNull();
  });

  it('renders evidence semantic classification results', async () => {
    renderPage();
    fireEvent.click(screen.getByLabelText('Windows Evidence / 证据分类'));

    await waitFor(() => expect(screen.getByText('证据语义分类')).toBeDefined());
    expect(screen.getAllByText('系统信息').length).toBeGreaterThan(0);
    expect(screen.getAllByText('事件日志').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Windows/System32/winevt/Logs/System.evtx').length).toBeGreaterThan(0);
    expect(screen.getAllByText('已发现候选').length).toBeGreaterThan(0);

    expect(screen.queryByRole('button', { name: /开始证据分类/ })).toBeNull();
  });

  it('does not expose a manual Windows extraction action', async () => {
    renderPage();
    expect(screen.queryByRole('button', { name: /运行分析/ })).toBeNull();
  });

  it('does not expose a manual Linux extraction action', async () => {
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [windowsDataSource, linuxDataSource],
      }),
    );

    renderPage();
    fireEvent.click(screen.getByLabelText('Linux Server'));
    await waitFor(() => expect(screen.getByText('Linux 痕迹分析')).toBeDefined());
    expect(screen.queryByRole('button', { name: /运行分析/ })).toBeNull();
  });

  it('switches to the matching platform view when selecting a data source', async () => {
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [windowsDataSource, linuxDataSource],
      }),
    );

    renderPage();
    fireEvent.click(screen.getByLabelText('Linux Server'));

    await waitFor(() => expect(screen.getByText('Linux 痕迹分析')).toBeDefined());
    expect(screen.queryByRole('tab', { name: /系统信息/ })).toBeNull();
  });

  it('navigates to a source child from the sidebar tree', async () => {
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [windowsDataSource, linuxDataSource],
      }),
    );

    renderPage();
    fireEvent.click(screen.getByLabelText('Linux Server / 系统日志'));

    await waitFor(() => expect(useAnalysisStore.getState().selectedDataSourceId).toBe('ds-linux'));
    expect(screen.getByLabelText('Linux Server / 系统日志').getAttribute('aria-current')).toBe('true');
  });

  it('only selects and displays catalog-ready data sources with a supported platform', async () => {
    const pendingSource = {
      ...windowsDataSource,
      id: 'ds-pending',
      name: 'Pending Windows',
      importState: 'pending',
    } satisfies DataSourceSummary;
    const failedSource = {
      ...linuxDataSource,
      id: 'ds-failed',
      name: 'Failed Linux',
      importState: 'failed',
    } satisfies DataSourceSummary;
    const unsupportedSource = {
      ...windowsDataSource,
      id: 'ds-unsupported',
      name: 'Unsupported Platform',
      platform: 'macos' as DataSourceSummary['platform'],
    } satisfies DataSourceSummary;
    mocks.dataSources.mockReturnValue(
      queryState({
        data: [pendingSource, failedSource, unsupportedSource, linuxDataSource],
      }),
    );

    renderPage();

    await waitFor(() => expect(screen.getByText('Linux 痕迹分析')).toBeDefined());
    expect(screen.getByLabelText('Linux Server')).toBeDefined();
    expect(screen.queryByLabelText('Pending Windows')).toBeNull();
    expect(screen.queryByLabelText('Failed Linux')).toBeNull();
    expect(screen.queryByLabelText('Unsupported Platform')).toBeNull();
    expect(useAnalysisStore.getState().selectedDataSourceId).toBe('ds-linux');
  });

  it('refreshes only Windows queries for a persisted Windows source', async () => {
    const systemRefetch = vi.fn().mockResolvedValue(undefined);
    const evidenceRefetch = vi.fn().mockResolvedValue(undefined);
    const registryRefetch = vi.fn().mockResolvedValue(undefined);
    const registryStructuredRefetch = vi.fn().mockResolvedValue(undefined);
    const browserRefetch = vi.fn().mockResolvedValue(undefined);
    const emailRefetch = vi.fn().mockResolvedValue(undefined);
    const eventLogRefetch = vi.fn().mockResolvedValue(undefined);
    const classificationsRefetch = vi.fn().mockResolvedValue(undefined);
    const linuxRefetch = vi.fn().mockResolvedValue(undefined);
    mocks.systemInfo.mockReturnValue(queryState({ refetch: systemRefetch }));
    mocks.evidenceSummary.mockReturnValue(queryState({ refetch: evidenceRefetch }));
    mocks.registrySummary.mockReturnValue(queryState({ refetch: registryRefetch }));
    mocks.registryStructured.mockReturnValue(queryState({ refetch: registryStructuredRefetch }));
    mocks.browserSummary.mockReturnValue(queryState({ refetch: browserRefetch }));
    mocks.emailSummary.mockReturnValue(queryState({ refetch: emailRefetch }));
    mocks.eventLogSummary.mockReturnValue(queryState({ refetch: eventLogRefetch }));
    mocks.classifications.mockReturnValue(queryState({ refetch: classificationsRefetch }));
    mocks.linuxSummary.mockReturnValue(queryState({ refetch: linuxRefetch }));

    renderPage();
    await waitFor(() => expect(screen.getByLabelText('Windows Evidence')).toBeDefined());
    fireEvent.click(screen.getByRole('button', { name: /刷新/ }));

    await waitFor(() => expect(systemRefetch).toHaveBeenCalledTimes(1));
    expect(evidenceRefetch).not.toHaveBeenCalled();
    expect(registryRefetch).not.toHaveBeenCalled();
    expect(registryStructuredRefetch).not.toHaveBeenCalled();
    expect(browserRefetch).not.toHaveBeenCalled();
    expect(emailRefetch).not.toHaveBeenCalled();
    expect(eventLogRefetch).not.toHaveBeenCalled();
    expect(classificationsRefetch).not.toHaveBeenCalled();
    expect(linuxRefetch).not.toHaveBeenCalled();
  });

  it('enables only active-tab Windows queries on mount and activates files board on switch', async () => {
    renderPage();

    expect(mocks.systemInfo).toHaveBeenLastCalledWith(windowsDataSource, true);
    expect(mocks.evidenceSummary).toHaveBeenLastCalledWith(windowsDataSource, false);
    expect(mocks.registrySummary).toHaveBeenLastCalledWith(expect.objectContaining({ enabled: false }));
    expect(mocks.registryStructured).toHaveBeenLastCalledWith(windowsDataSource, false);
    expect(mocks.browserSummary).toHaveBeenLastCalledWith(expect.objectContaining({ enabled: false }));
    expect(mocks.emailSummary).toHaveBeenLastCalledWith(expect.objectContaining({ enabled: false }));
    expect(mocks.eventLogSummary).toHaveBeenLastCalledWith(expect.objectContaining({ enabled: false }));
    expect(mocks.classifications).toHaveBeenLastCalledWith(windowsDataSource, 300, false);

    fireEvent.click(screen.getByLabelText('Windows Evidence / 文件分类'));
    await waitFor(() => expect(mocks.classifications).toHaveBeenLastCalledWith(windowsDataSource, 300, true));
  });

  it('refreshes and displays only Linux analysis for a persisted Linux source', async () => {
    const windowsRefetch = vi.fn().mockResolvedValue(undefined);
    const linuxRefetch = vi.fn().mockResolvedValue(undefined);
    mocks.dataSources.mockReturnValue(queryState({ data: [linuxDataSource] }));
    mocks.systemInfo.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.evidenceSummary.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.registrySummary.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.registryStructured.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.browserSummary.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.emailSummary.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.eventLogSummary.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.classifications.mockReturnValue(queryState({ refetch: windowsRefetch }));
    mocks.linuxSummary.mockReturnValue(queryState({ refetch: linuxRefetch }));

    renderPage();
    await waitFor(() => expect(screen.getByText(i18n.t('linuxArtifacts.noSummary'))).toBeDefined());
    expect(screen.queryByRole('tab', { name: /系统信息/ })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /刷新/ }));
    await waitFor(() => expect(linuxRefetch).toHaveBeenCalledTimes(1));
    expect(windowsRefetch).not.toHaveBeenCalled();
  });

  it('renders registry, browser and email extraction tabs', async () => {
    renderPage();

    fireEvent.click(screen.getByLabelText('Windows Evidence / 注册表'));
    await waitFor(() => expect(screen.getByText('用户账户')).toBeDefined());
    // registry panel renders sub-tabs for structured views without a hero heading
    expect(screen.queryByRole('heading', { name: '注册表提取' })).toBeNull();
    expect(screen.getByText('原始键值')).toBeDefined();

    fireEvent.click(screen.getByLabelText('Windows Evidence / 浏览器记录'));
    await waitFor(() => expect(screen.getAllByText('浏览器记录').length).toBeGreaterThan(0));
    expect(screen.getByText('Incident Response Playbook')).toBeDefined();
    expect(screen.getByText('Edge')).toBeDefined();
    expect(screen.getByText('Firefox')).toBeDefined();
    expect(screen.getByText('C:/Users/Admin/Downloads/triage.zip')).toBeDefined();

    fireEvent.click(screen.getByLabelText('Windows Evidence / 邮件信息'));
    await waitFor(() => expect(screen.getAllByText('邮件信息').length).toBeGreaterThan(0));
    expect(screen.getByText('Initial triage notes')).toBeDefined();
    expect(screen.getByText('alice@example.com')).toBeDefined();

    // Click the first email row to expand the detail card.
    fireEvent.click(screen.getByText('Initial triage notes'));
    await waitFor(() => expect(screen.getByText('Message-ID:')).toBeDefined());
    expect(screen.getByText('<mock-incident-1@example.com>')).toBeDefined();
    expect(screen.getAllByText('lead@example.com').length).toBeGreaterThan(0);
    expect(screen.getAllByText('hidden@example.com').length).toBeGreaterThan(0);
    expect(screen.getAllByText('triage.csv').length).toBeGreaterThan(0);
    expect(screen.getByText('Reply-To:')).toBeDefined();
    expect(screen.getByText('reply@example.com')).toBeDefined();
    expect(screen.getByText('Bcc:')).toBeDefined();
    expect(screen.getByText('In-Reply-To:')).toBeDefined();
    expect(screen.getByText('X-Mailer:')).toBeDefined();
    expect(screen.getByText('192.168.1.1')).toBeDefined();
    expect(screen.getByText('纯文本')).toBeDefined();
    expect(screen.getByText('HTML')).toBeDefined();
  });

  it('renders notParsed system info without fake facts', () => {
    mocks.systemInfo.mockReturnValue(
      queryState({
        data: {
          networkAdapters: [],
          bootHistory: [],
          status: 'notParsed',
          warnings: ['Registry hive 缺失或损坏，系统字段未解析。'],
          provenance: [
            {
              dataSourceId: 'ds-1',
              artifactPath: 'Windows/System32/config/SYSTEM',
              parser: 'registry.system',
              parsedAt: '2026-06-01T10:00:00Z',
              status: 'notParsed',
              warnings: ['registry hive shorter than base block'],
            },
          ],
          fieldProvenance: [],
        },
      }),
    );

    renderPage();

    expect(screen.getAllByText('未解析').length).toBeGreaterThan(0);
    expect(screen.getByText('registry hive shorter than base block')).toBeDefined();
    expect(screen.getByText('字段级 Registry provenance 暂不可用。')).toBeDefined();
    expect(screen.queryByText('FORENSICS-PC')).toBeNull();
    expect(screen.queryByText('Windows 10')).toBeNull();
  });

  it('renders file classification board from hook data', async () => {
    renderPage();
    fireEvent.click(screen.getByLabelText('Windows Evidence / 文件分类'));

    await waitFor(() => expect(screen.getByText('文档')).toBeDefined());
    expect(screen.getByText('PDF 文档')).toBeDefined();
    expect(screen.getAllByText('doc.pdf').length).toBeGreaterThan(0);
    expect(screen.getByText('PDF')).toBeDefined();
    expect(screen.getByText('魔数')).toBeDefined();
  });
});
