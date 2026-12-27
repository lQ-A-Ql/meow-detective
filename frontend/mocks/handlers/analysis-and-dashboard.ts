import caseHome from '../case-home.json';
import analysisData from '../data2.json';
import timelineData from '../data.json';
import {
  GraphEdgeType,
  GraphNodeType,
  GetGraphSnapshotResponseSchema,
  GetNodeNeighborhoodResponseSchema,
  GetProvenanceChainResponseSchema,
  ListGraphNodesResponseSchema,
  QueryGraphResponseSchema,
} from '@/gen/proto/meow/graph/v1/graph_pb';
import { ParseStatus } from '@/gen/proto/meow/analysis/v1/common_pb';
import {
  AndroidDeviceInfoResponseSchema,
  AndroidPackageSummaryResponseSchema,
  EvidenceClassificationSummaryResponseSchema,
  SystemInfoResponseSchema,
} from '@/gen/proto/meow/analysis/v1/system_pb';
import { GetFileClassificationBoardResponseSchema } from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import {
  RegistryExtractionSummaryResponseSchema,
  RegistryStructuredSummaryResponseSchema,
} from '@/gen/proto/meow/analysis/v1/registry_pb';
import { BrowserHistorySummaryResponseSchema } from '@/gen/proto/meow/analysis/v1/browser_pb';
import { EmailExtractionSummaryResponseSchema } from '@/gen/proto/meow/analysis/v1/email_pb';
import { EvtxEventSummaryResponseSchema } from '@/gen/proto/meow/analysis/v1/events_pb';
import { LinuxArtifactSummaryResponseSchema } from '@/gen/proto/meow/analysis/v1/linux_pb';
import { CaseOverviewResponseSchema } from '@/gen/proto/meow/analysis/v1/case_overview_pb';
import { CorrelationCoverageStatus } from '@/gen/proto/meow/analysis/v1/coverage_pb';
import { PluginFamilyEntriesResponseSchema, PluginModulesResponseSchema } from '@/gen/proto/meow/analysis/v1/plugin_pb';
import { asBigInt, evTime, fileRef, MOCK_CASE_ID, ok, type MockHandler } from '../proto-util';

const nodeTypeMap: Record<string, GraphNodeType> = {
  file: GraphNodeType.FILE,
  artifact: GraphNodeType.ARTIFACT,
  timelineEvent: GraphNodeType.TIMELINE_EVENT,
  timeline: GraphNodeType.TIMELINE_EVENT,
  entity: GraphNodeType.ENTITY,
  lead: GraphNodeType.LEAD,
};

const edgeTypeMap: Record<string, GraphEdgeType> = {
  contains: GraphEdgeType.CONTAINS,
  references: GraphEdgeType.REFERENCES,
  correlates: GraphEdgeType.CORRELATES_WITH,
  derives: GraphEdgeType.DERIVES_FROM,
  precedes: GraphEdgeType.PRECEDES,
  cites: GraphEdgeType.CITES,
  annotates: GraphEdgeType.ANNOTATES,
};

const graphNodes = analysisData.graphSnapshot.nodes.map((node, index) => ({
  id: node.id,
  caseId: MOCK_CASE_ID,
  nodeType: nodeTypeMap[node.nodeType] ?? GraphNodeType.FILE,
  label: node.label,
  summary: node.sourceObjectId ?? '',
  tags: index % 2 === 0 ? ['high-value'] : [],
  createdAt: '2026-10-10T10:00:00Z',
}));

const graphEdges = analysisData.graphSnapshot.edges.map((edge, index) => ({
  id: `edge-mock-${index + 1}`,
  caseId: MOCK_CASE_ID,
  sourceId: edge.sourceId,
  targetId: edge.targetId,
  edgeType: edgeTypeMap[edge.edgeType] ?? GraphEdgeType.REFERENCES,
  confidence: edge.confidence ?? 0.85,
  createdAt: '2026-10-10T10:05:00Z',
}));

const nodeCountByType = Object.fromEntries(
  Object.entries(analysisData.graphSnapshot.nodeCountByType).map(([k, v]) => [k, asBigInt(v)]),
);
const edgeCountByType = Object.fromEntries(
  Object.entries(analysisData.graphSnapshot.edgeCountByType).map(([k, v]) => [k, asBigInt(v)]),
);

export const analysisAndDashboardHandlers: Record<string, MockHandler> = {
  get_case_overview_snapshot: () =>
    ok(CaseOverviewResponseSchema, {
      generatedAt: evTime('2026-10-10T11:45:00Z'),
      dataSources: caseHome.dataSources.map((source) => ({
        id: source.id,
        name: source.name,
        kind: source.kind,
        sourcePath: source.sourcePath,
        importedAt: source.importedAt,
        fileCount: asBigInt(source.fileCount),
        platform: source.platform,
        profile: source.profile,
        importState: source.importState,
        warnings: [],
        linuxRootMounts: [],
        partitions: [],
      })),
      timelineEventCount: asBigInt(timelineData.timelineEvents.length),
      artifactFamilyCounts: analysisData.artifactFamilyCounts.map((item) => ({
        family: item.family,
        count: asBigInt(item.count),
      })),
      correlationStatistics: {
        nodeCount: analysisData.graphSnapshot.totalNodes,
        edgeCount: analysisData.graphSnapshot.totalEdges,
        clusterCount: analysisData.correlationSnapshot.clusterCount,
        leadCount: analysisData.correlationSnapshot.leadCount,
        familyCoverage: analysisData.correlationSnapshot.familyCoverage.map((entry, idx) => ({
          family: entry.family,
          displayName: entry.family,
          status:
            idx % 3 === 0
              ? CorrelationCoverageStatus.COVERED
              : idx % 3 === 1
                ? CorrelationCoverageStatus.REVIEW
                : CorrelationCoverageStatus.MISSING,
          leadCount: entry.leadCount,
          highConfidenceLeadCount: Math.max(0, entry.leadCount - 1),
          reviewLeadCount: entry.leadCount > 0 ? 1 : 0,
          clusterCount: entry.clusterCount,
          sampleSignals: ['Shared sourceObjectId correlation'],
        })),
      },
      platformCoverage: {
        windowsArtifactFamilies: 12,
        linuxArtifactFamilies: 9,
        crossPlatformArtifactFamilies: 3,
        unknownArtifactFamilies: 1,
        totalFamilies: 25,
        windowsFamilies: ['browser', 'evtx', 'prefetch', 'registry', 'lnk', 'recyclebin', 'sru', 'usb'],
        linuxFamilies: ['journal', 'wtmp', 'history', 'apt', 'cron', 'accounts', 'web', 'mysql'],
        crossPlatformFamilies: ['timeline', 'entity', 'search'],
        unknownFamilies: [],
      },
      batchStatus: { totalJobs: 2, activeJobs: 1, queuedJobs: 0, completedJobs: 1, failedJobs: 0 },
    }),

  get_graph_snapshot: () =>
    ok(GetGraphSnapshotResponseSchema, {
      nodeCountByType,
      edgeCountByType,
      totalNodes: asBigInt(analysisData.graphSnapshot.totalNodes),
      totalEdges: asBigInt(analysisData.graphSnapshot.totalEdges),
      density: 0.0842,
      largestComponentSize: asBigInt(Math.max(1, graphNodes.length - 1)),
      dataSourceCount: 3,
      crossSourceEntityCount: 4n,
      crossSourceEdgeCount: 6n,
      seedIds: graphNodes.slice(0, 2).map((node) => node.id),
      projectionStatus: 'ready',
      projectionBuiltAt: '2026-10-10T11:40:00Z',
    }),
  query_graph: () =>
    ok(QueryGraphResponseSchema, {
      nodes: graphNodes,
      edges: graphEdges,
      nodeCount: graphNodes.length,
      edgeCount: graphEdges.length,
      truncated: false,
      maxDepthReached: 2,
      dataSourceIds: ['source-mock-e01', 'source-mock-linux'],
    }),
  list_graph_nodes: () => ok(ListGraphNodesResponseSchema, { nodes: graphNodes }),
  get_node_neighborhood: () =>
    ok(GetNodeNeighborhoodResponseSchema, {
      nodes: graphNodes.slice(0, 3),
      edges: graphEdges.slice(0, 2),
      nodeCount: 3,
      edgeCount: 2,
      truncated: false,
      maxDepthReached: 1,
      dataSourceIds: ['source-mock-e01'],
    }),
  get_provenance_chain: () =>
    ok(GetProvenanceChainResponseSchema, {
      entries: [
        {
          edgeId: graphEdges[0]?.id ?? 'edge-1',
          sourceRuleId: 'rule-path-match',
          sourceParser: 'evtx',
          extractionTimestamp: '2026-10-10T10:12:00Z',
          parserVersion: '1.0.0',
        },
      ],
    }),

  get_system_info: () =>
    ok(SystemInfoResponseSchema, {
      computerName: 'WIN-LAB-01',
      osVersion: 'Windows 11 Enterprise 23H2',
      buildNumber: '22631.4169',
      registeredOwner: 'Meow Lab Investigator',
      timezone: 'China Standard Time (UTC+08:00)',
      installDate: evTime('2025-03-14T08:00:00Z'),
      shutdownTime: evTime('2026-10-10T09:15:22Z'),
      status: ParseStatus.PARSED,
      warnings: [],
      networkAdapters: [
        {
          name: 'Intel(R) Ethernet Connection I219-LM',
          macAddress: '00:1B:44:11:3A:B7',
          ipAddresses: ['10.20.8.21'],
        },
      ],
      bootHistory: [
        {
          timestamp: evTime('2026-10-10T08:58:01Z'),
          bootType: 'Normal Boot',
          source: 'System.evtx',
          eventId: 12,
          provenance: {
            parser: 'evtx',
            artifactPath: 'C:\\Windows\\System32\\winevt\\Logs\\System.evtx',
            dataSourceId: 'source-mock-e01',
            parsedAt: evTime('2026-10-10T10:00:00Z'),
            status: ParseStatus.PARSED,
            warnings: [],
          },
        },
      ],
      provenance: [
        {
          parser: 'registry-system',
          artifactPath: 'C:\\Windows\\System32\\config\\SYSTEM',
          dataSourceId: 'source-mock-e01',
          parsedAt: evTime('2026-10-10T10:00:00Z'),
          status: ParseStatus.PARSED,
          warnings: [],
        },
      ],
      fieldProvenance: [
        {
          field: 'computerName',
          hivePath: 'C:\\Windows\\System32\\config\\SYSTEM',
          keyPath: 'ControlSet001\\Control\\ComputerName\\ComputerName',
          valueName: 'ComputerName',
          parser: 'registry-system',
        },
      ],
    }),

  get_evidence_classification_summary: () =>
    ok(EvidenceClassificationSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T11:30:00Z'),
      warnings: [],
      totals: {
        categoryCount: 4n,
        candidateFileCount: 1284n,
        totalSize: 482_344_960n,
        artifactCount: 963n,
      },
      categories: [
        {
          category: 'Executables',
          displayName: '可执行程序',
          status: ParseStatus.PARSED,
          fileCount: 312n,
          totalSize: 214_560_000n,
          artifactCount: 48n,
          confidence: 0.94,
          warnings: [],
          sources: [],
        },
        {
          category: 'EventLogs',
          displayName: '事件日志',
          status: ParseStatus.PARSED,
          fileCount: 146n,
          totalSize: 128_000_000n,
          artifactCount: 620n,
          confidence: 0.98,
          warnings: [],
          sources: [],
        },
      ],
    }),

  get_file_classification_board: () =>
    ok(GetFileClassificationBoardResponseSchema, {
      status: 'parsed',
      generatedAt: '2026-10-10T11:30:00Z',
      totalFiles: 185204n,
      totalSize: 511_705_088_000n,
      magicClassifiedCount: 4200n,
      metadataClassifiedCount: 181004n,
      groups: [
        {
          category: 'Documents',
          displayName: 'Documents',
          fileCount: 14280n,
          totalSize: 18_420_000_000n,
          subcategories: [
            {
              name: 'pdf',
              fileCount: 1280n,
              totalSize: 4_120_000_000n,
              truncated: false,
              files: [
                {
                  evidenceRef: fileRef('source-mock-e01', 'mock-file-pdf'),
                  name: 'incident-brief.pdf',
                  path: '[P1] Windows/Users/Analyst/Documents/incident-brief.pdf',
                  size: 1_024_000n,
                  magicType: 'application/pdf',
                  classificationSource: 'magic',
                },
              ],
            },
          ],
        },
        {
          category: 'Executables',
          displayName: 'Executables',
          fileCount: 312n,
          totalSize: 214_560_000n,
          subcategories: [
            {
              name: 'exe',
              fileCount: 280n,
              totalSize: 192_000_000n,
              truncated: false,
              files: [
                {
                  evidenceRef: fileRef('source-mock-e01', 'mock-file-pwsh'),
                  name: 'powershell.exe',
                  path: '[P1] Windows/Windows/System32/WindowsPowerShell/v1.0/powershell.exe',
                  size: 452_096n,
                  magicType: 'application/x-dosexec',
                  classificationSource: 'magic',
                },
              ],
            },
          ],
        },
      ],
      warnings: [],
    }),

  get_registry_extraction_summary: () =>
    ok(RegistryExtractionSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T10:15:00Z'),
      warnings: [],
      values: [],
      total: 0n,
    }),

  get_registry_structured_summary: () =>
    ok(RegistryStructuredSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T10:15:00Z'),
      warnings: [],
      samUsers: [
        {
          username: 'Administrator',
          rid: 500,
          ridHex: '0x1f4',
          sid: 'S-1-5-21-1029384756-500',
          accountStatus: 'enabled',
          groups: ['Administrators'],
          loginCount: 24,
          lastLogin: evTime('2026-10-10T09:43:18Z'),
          profilePath: 'C:\\Users\\Administrator',
          dataSourceId: 'source-mock-e01',
          hivePath: 'C:\\Windows\\System32\\config\\SAM',
          keyPath: 'SAM\\Domains\\Account\\Users\\000001F4',
          parser: 'sam',
        },
        {
          username: 'Analyst',
          rid: 1001,
          ridHex: '0x3e9',
          sid: 'S-1-5-21-1029384756-1001',
          accountStatus: 'enabled',
          groups: ['Users'],
          loginCount: 18,
          lastLogin: evTime('2026-10-10T09:12:04Z'),
          profilePath: 'C:\\Users\\Analyst',
          dataSourceId: 'source-mock-e01',
          hivePath: 'C:\\Windows\\System32\\config\\SAM',
          keyPath: 'SAM\\Domains\\Account\\Users\\000003E9',
          parser: 'sam',
        },
      ],
      hardwareDevices: [],
      userAssistEntries: [
        {
          programPath: 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe',
          execCount: 7,
          lastExecTime: evTime('2026-10-10T09:44:05Z'),
        },
      ],
      networkAdapters: [],
      networkProfiles: [],
      installedSoftware: [],
      usbDevices: [],
      hiveOverviews: [],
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
    }),

  get_browser_history_summary: () =>
    ok(BrowserHistorySummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T10:20:00Z'),
      warnings: [],
      visitTotal: 2n,
      downloadTotal: 1n,
      cookieTotal: 0n,
      sessionTotal: 0n,
      passwordTotal: 0n,
      extensionTotal: 0n,
      visits: [
        {
          artifactId: 'visit-1',
          browser: 'Chrome',
          profile: 'Default',
          url: 'https://portal.example.local/login',
          title: 'Internal Portal',
          visitTime: evTime('2026-10-10T09:20:00Z'),
          visitCount: 5n,
        },
        {
          artifactId: 'visit-2',
          browser: 'Edge',
          profile: 'Default',
          url: 'https://docs.example.local/runbook',
          title: 'Incident Runbook',
          visitTime: evTime('2026-10-10T09:25:14Z'),
          visitCount: 2n,
        },
      ],
      downloads: [
        {
          artifactId: 'dl-1',
          browser: 'Chrome',
          profile: 'Default',
          url: 'https://portal.example.local/files/update.zip',
          targetPath: 'C:\\Users\\Analyst\\Downloads\\update.zip',
          startTime: evTime('2026-10-10T09:22:08Z'),
          totalBytes: 4_812_930n,
        },
      ],
      cookies: [],
      sessions: [],
      passwords: [],
      extensions: [],
    }),

  get_email_extraction_summary: () =>
    ok(EmailExtractionSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T10:22:00Z'),
      warnings: [],
      total: 1n,
      accounts: [],
      messages: [
        {
          artifactId: 'mail-1',
          fileId: 'mock-file-mail',
          sourcePath: 'C:\\Users\\Analyst\\AppData\\Local\\Microsoft\\Outlook\\inbox.pst',
          subject: 'Urgent password reset verification',
          from: 'security-alert@example.invalid',
          to: ['analyst@example.local'],
          cc: [],
          bcc: [],
          sentAt: evTime('2026-10-10T08:12:00Z'),
          messageId: '<msg-mock-1@example.invalid>',
          references: [],
          bodyPreview: 'Please review the attached sign-in audit summary.',
          headers: [],
          attachments: [],
          attachmentDetails: [],
          attachmentCount: 0n,
        },
      ],
    }),

  get_evtx_event_summary: () =>
    ok(EvtxEventSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T10:25:00Z'),
      warnings: [],
      pageTotal: 2n,
      totalCount: 2n,
      bootShutdownCount: 1n,
      logonLogoffCount: 1n,
      privilegeEscalationCount: 0n,
      processExecutionCount: 0n,
      accountManagementCount: 0n,
      scheduledTaskCount: 0n,
      applicationCrashCount: 0n,
      softwareInstallationCount: 0n,
      otherCount: 0n,
      bootEvents: [
        {
          eventId: 12,
          provider: 'Microsoft-Windows-Kernel-General',
          kind: 'boot',
          sourcePath: 'C:\\Windows\\System32\\winevt\\Logs\\System.evtx',
          timestamp: evTime('2026-10-10T08:58:01Z'),
          note: 'The operating system started at system time 2026-10-10T08:58:01Z.',
          details: {},
        },
      ],
      securityEvents: [
        {
          eventId: 4624,
          provider: 'Microsoft-Windows-Security-Auditing',
          kind: 'logon',
          sourcePath: 'C:\\Windows\\System32\\winevt\\Logs\\Security.evtx',
          timestamp: evTime('2026-10-10T09:43:18Z'),
          targetUser: 'Analyst',
          logonType: '3',
          ipAddress: '10.20.8.14',
          details: {},
        },
      ],
      applicationEvents: [],
    }),

  get_linux_artifact_summary: () =>
    ok(LinuxArtifactSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      generatedAt: evTime('2026-10-10T10:40:00Z'),
      warnings: [],
      coverageNotes: ['PVE cluster host disk01 analyzed; BlueStore disk02 metadata-only.'],
      truncated: false,
      journalCount: 1n,
      textLogCount: 0n,
      loginCount: 1n,
      bashCommandCount: 1n,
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
      journalEntries: [
        {
          artifactId: 'j-1',
          fileId: 'mock-file-journal',
          sourcePath: '/var/log/journal/system.journal',
          timestamp: evTime('2026-10-10T10:02:11Z'),
          systemdUnit: 'sshd.service',
          hostname: 'pve-node-01',
          priority: 6,
          message: 'Accepted publickey for root from 10.20.8.14 port 54322 ssh2',
        },
      ],
      loginRecords: [
        {
          artifactId: 'login-1',
          fileId: 'mock-file-wtmp',
          sourcePath: '/var/log/wtmp',
          user: 'root',
          terminal: 'pts/0',
          host: '10.20.8.14',
          pid: 1284,
          loginTime: evTime('2026-10-10T10:02:12Z'),
          recordType: 7,
        },
      ],
      bashCommands: [
        {
          artifactId: 'bash-1',
          fileId: 'mock-file-bash',
          sourcePath: '/root/.bash_history',
          command: 'pvecm status && ceph -s',
          lineNumber: 42n,
          timestamp: evTime('2026-10-10T10:03:00Z'),
        },
      ],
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
    }),

  get_android_device_info: () =>
    ok(AndroidDeviceInfoResponseSchema, {
      status: ParseStatus.PARSED,
      warnings: [],
      facts: [
        {
          field: 'model',
          value: 'Pixel 8',
          confidence: 'high',
          sourceFileId: 'android-build-prop',
          sourcePath: 'system/build.prop',
          parser: 'build_prop',
        },
        {
          field: 'manufacturer',
          value: 'Google',
          confidence: 'high',
          sourceFileId: 'android-build-prop',
          sourcePath: 'system/build.prop',
          parser: 'build_prop',
        },
        {
          field: 'androidVersion',
          value: '14',
          confidence: 'high',
          sourceFileId: 'android-build-prop',
          sourcePath: 'system/build.prop',
          parser: 'build_prop',
        },
        {
          field: 'sdkInt',
          value: '34',
          confidence: 'high',
          sourceFileId: 'android-build-prop',
          sourcePath: 'system/build.prop',
          parser: 'build_prop',
        },
      ],
    }),
  get_android_package_summary: () =>
    ok(AndroidPackageSummaryResponseSchema, {
      status: ParseStatus.PARSED,
      warnings: [],
      totalCount: 1n,
      pageTotal: 1n,
      packages: [
        {
          packageName: 'com.android.chrome',
          appName: 'Chrome',
          versionCode: '666807033',
          userId: 0,
          installer: 'com.android.vending',
          sourceFileId: 'android-packages',
          sourcePath: 'data/system/packages.xml',
          parser: 'android_packages',
        },
      ],
    }),
  list_plugin_modules: () => ok(PluginModulesResponseSchema, { items: [] }),
  get_plugin_family_entries: () =>
    ok(PluginFamilyEntriesResponseSchema, { entries: [], totalCount: 0n, truncated: false }),
};
