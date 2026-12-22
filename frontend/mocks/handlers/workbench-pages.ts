import timelineData from '../data.json';
import analysisData from '../data2.json';
import platformData from '../data3.json';
import tree from '../tree.json';
import { attributeInput } from '@/lib/api/attributes-codec';
import { SearchFilesRequestSchema, SearchFilesResponseSchema } from '@/gen/proto/meow/search/v1/search_pb';
import { ContentIndexCoverageResponseSchema } from '@/gen/proto/meow/content/index/v1/index_pb';
import {
  GetTimelineEventByIdResponseSchema,
  GetTimelineEventsResponseSchema,
} from '@/gen/proto/meow/timeline/v1/timeline_pb';
import { GetTimelineFacetsResponseSchema } from '@/gen/proto/meow/timeline/facets/v1/facets_pb';
import {
  GetTimelineProjectionStatusResponseSchema,
  ProjectionState,
  RebuildTimelineProjectionResponseSchema,
} from '@/gen/proto/meow/timeline/projection/v1/projection_pb';
import {
  GetArtifactByIdResponseSchema,
  GetArtifactFamiliesResponseSchema,
  GetArtifactFamilyCountsResponseSchema,
  GetArtifactRowsRequestSchema,
  GetArtifactRowsResponseSchema,
} from '@/gen/proto/meow/artifacts/v1/artifacts_pb';
import {
  LinuxEvidenceSetSummaryResponseSchema,
  LinuxEvidenceSetsResponseSchema,
} from '@/gen/proto/meow/analysis/v1/cluster_pb';
import { GetInfrastructureGraphResponseSchema } from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import {
  BootRoute,
  BypassAccountsResponseSchema,
  GuestPhase,
  InstallPlatform,
  LinuxAccountsResponseSchema,
  ListSessionsResponseSchema,
  PreflightResponseSchema,
  SessionResponseSchema,
  SessionState,
} from '@/gen/proto/meow/emulation/v1/emulation_pb';
import {
  ExportReportResponseSchema,
  GetReportHistoryResponseSchema,
  ReportFormat,
  ReportStatus,
  SaveReportResponseSchema,
} from '@/gen/proto/meow/report/v1/report_pb';
import {
  GetLogResponseSchema,
  LogLevel,
  ReadLogsRequestSchema,
  ReadLogsResponseSchema,
  ReopenLogWriterResponseSchema,
} from '@/gen/proto/meow/application/logs/v1/logs_pb';
import {
  GetSettingsResponseSchema,
  ImportAnalysisMode,
  ResourceProfile,
  SaveSettingsRequestSchema,
  SaveSettingsResponseSchema,
} from '@/gen/proto/meow/application/settings/v1/settings_pb';
import {
  CallHostToolRequestSchema,
  CallHostToolResponseSchema,
  HostStatusResponseSchema,
  ListHostToolsResponseSchema,
  SetHostSettingsRequestSchema,
} from '@/gen/proto/meow/mcp/v1/management_pb';
import { UpdateInfoResponseSchema } from '@/gen/proto/meow/application/update/v1/update_pb';
import {
  artifactRef,
  asBigInt,
  decode,
  fileRef,
  MOCK_CASE_ID,
  mockOrigin,
  ok,
  timelineRef,
  type MockHandler,
} from '../proto-util';

let currentSettings = {
  caseRoot: 'D:/mock-cases',
  imageSearchPaths: ['D:/mock-evidence'],
  maxImportWorkers: 4,
  maxAnalysisWorkers: 4,
  importAnalysisMode: ImportAnalysisMode.BUDGETED_CONTENT,
  resourceProfile: ResourceProfile.WORKSTATION,
  hexChunkBytes: 65536,
  maxViewerRangeLength: 1048576,
  maxInlineImagePreviewBytes: 8388608n,
  maxInlineMediaPreviewBytes: 16777216n,
  activeResourcePolicy: {
    profile: ResourceProfile.WORKSTATION,
    rootBytes: 1_610_612_736n,
    residentTargetBytes: 2_147_483_648n,
  },
};

let mcpSettings = {
  enabled: true,
  bindHost: '127.0.0.1',
  port: 3001,
  disabledTools: [] as string[],
};

const sampleLogs = [
  {
    sessionId: 'mock-session',
    sequence: 1n,
    timestamp: '2026-10-10T11:40:01Z',
    level: LogLevel.INFO,
    target: 'import_core::pipeline',
    message: 'Started E01 catalog enumeration for WIN-FORENSICS-01.E01',
    fields: { caseId: MOCK_CASE_ID, dataSourceId: 'source-mock-e01', jobId: 'job-mock-import' },
    threadId: 'worker-1',
    truncated: false,
  },
  {
    sessionId: 'mock-session',
    sequence: 2n,
    timestamp: '2026-10-10T11:40:15Z',
    level: LogLevel.INFO,
    target: 'search::indexer',
    message: 'Search index committed 248,631 entries across 3 data sources',
    fields: { caseId: MOCK_CASE_ID, dataSourceId: 'source-mock-e01', jobId: 'job-mock-index' },
    threadId: 'worker-2',
    truncated: false,
  },
  {
    sessionId: 'mock-session',
    sequence: 3n,
    timestamp: '2026-10-10T11:41:08Z',
    level: LogLevel.WARNING,
    target: 'image_android::sparse',
    message: 'Sparse chunk trailing padding detected in pixel8-super.simg; skipped 4096 zero bytes',
    fields: { caseId: MOCK_CASE_ID, dataSourceId: 'source-mock-android', jobId: 'job-mock-import' },
    threadId: 'worker-3',
    truncated: false,
  },
  {
    sessionId: 'mock-session',
    sequence: 4n,
    timestamp: '2026-10-10T11:42:19Z',
    level: LogLevel.ERROR,
    target: 'artifacts_windows::evtx',
    message: 'Failed to decode optional trailing record in Archive-Security.evtx (CRC mismatch)',
    fields: { caseId: MOCK_CASE_ID, dataSourceId: 'source-mock-e01', jobId: 'job-mock-import' },
    threadId: 'worker-4',
    truncated: false,
  },
];

const reportHistory = [
  {
    id: 'report-mock-001',
    fileName: 'case-2026-001-summary.html',
    status: ReportStatus.COMPLETED,
    createdAt: '2026-10-10T11:10:00Z',
    createdBy: 'Meow Lab',
    progress: 100,
    fileSize: 245_120n,
    request: { caseId: MOCK_CASE_ID, format: ReportFormat.HTML, sections: ['overview', 'timeline'] },
  },
  {
    id: 'report-mock-002',
    fileName: 'timeline-events.csv',
    status: ReportStatus.RUNNING,
    createdAt: '2026-10-10T11:44:00Z',
    createdBy: 'Meow Lab',
    progress: 48,
    request: { caseId: MOCK_CASE_ID, format: ReportFormat.CSV, sections: ['timeline'] },
  },
  {
    id: 'report-mock-003',
    fileName: 'full-evidence-export.json',
    status: ReportStatus.FAILED,
    createdAt: '2026-10-10T10:55:00Z',
    createdBy: 'Meow Lab',
    progress: 12,
    errorMessage: 'Target path already exists (overwrite=false)',
    request: { caseId: MOCK_CASE_ID, format: ReportFormat.JSON, sections: ['overview'] },
  },
];

const mappedArtifacts = analysisData.artifacts.map((item) => ({
  id: item.id,
  artifactType: item.artifactType,
  title: item.title,
  summary: item.summary,
  sourceObjectId: item.sourceObjectId,
  confidence: item.confidence ?? 0.9,
  createdAt: item.createdAt ?? '2026-10-10T10:00:00Z',
  attrs: Object.fromEntries(Object.entries(item.attrs ?? {}).map(([k, v]) => [k, attributeInput(v)])),
  evidenceRef: artifactRef('source-mock-e01', item.id),
  origin: mockOrigin(),
  sourceRef: fileRef('source-mock-e01', item.sourceObjectId ?? 'mock-file-pwsh'),
}));

const mappedTimeline = timelineData.timelineEvents.map((event) => ({
  id: event.id,
  ts: event.ts,
  eventType: event.eventType,
  title: event.title,
  description: event.description ?? event.title,
  dataSourceId: event.dataSourceId ?? 'source-mock-e01',
  evidenceRef: timelineRef(event.dataSourceId ?? 'source-mock-e01', event.id),
  origin: mockOrigin(),
  sourceRef: fileRef(event.dataSourceId ?? 'source-mock-e01', event.id),
}));

export const workbenchPagesHandlers: Record<string, MockHandler> = {
  // Search
  search_files_request: (payload) => {
    const req = decode(SearchFilesRequestSchema, payload);
    const needle = (req.query ?? '').trim().toLowerCase();
    const files = tree.files as Array<{
      id: string;
      name: string;
      path: string;
      dataSourceId: string;
      size?: number;
      deleted?: boolean;
      hidden?: boolean;
      system?: boolean;
      encrypted?: boolean;
    }>;
    const hits = files
      .filter((file) =>
        needle ? file.path.toLowerCase().includes(needle) || file.name.toLowerCase().includes(needle) : true,
      )
      .slice(0, req.limit ?? 50)
      .map((file) => ({
        fileId: file.id,
        dataSourceId: file.dataSourceId,
        dataSourceName:
          file.dataSourceId === 'source-mock-e01'
            ? 'WIN-FORENSICS-01.E01'
            : file.dataSourceId === 'source-mock-linux'
              ? 'PVE evidence set'
              : 'Pixel 8 sparse image',
        name: file.name,
        path: file.path,
        entryType: 'file',
        extension: file.name.includes('.') ? file.name.slice(file.name.lastIndexOf('.') + 1) : undefined,
        size: file.size !== undefined ? asBigInt(file.size) : undefined,
        deleted: Boolean(file.deleted),
        hidden: Boolean(file.hidden),
        system: Boolean(file.system),
        encrypted: Boolean(file.encrypted),
        evidenceRef: fileRef(file.dataSourceId, file.id),
        matchedSources: ['metadata'],
      }));
    return ok(SearchFilesResponseSchema, {
      total: asBigInt(hits.length),
      available: asBigInt(hits.length),
      truncated: false,
      tookMs: 11n,
      items: hits,
      coverage: {
        readySourceCount: platformData.searchCoverage.readySourceCount,
        indexedSourceCount: platformData.searchCoverage.indexedSourceCount,
        expectedEntryCount: asBigInt(platformData.searchCoverage.expectedEntryCount),
        indexedEntryCount: asBigInt(platformData.searchCoverage.indexedEntryCount),
        missingSourceIds: platformData.searchCoverage.missingSourceIds,
        complete: platformData.searchCoverage.complete,
      },
    });
  },
  get_content_index_coverage: () =>
    ok(ContentIndexCoverageResponseSchema, {
      stale: false,
    }),

  // Timeline
  get_timeline_events: () =>
    ok(GetTimelineEventsResponseSchema, {
      total: asBigInt(mappedTimeline.length),
      items: mappedTimeline,
    }),
  get_timeline_event_by_id: () => ok(GetTimelineEventByIdResponseSchema, mappedTimeline[0]),
  get_timeline_facets: () =>
    ok(GetTimelineFacetsResponseSchema, {
      totalEvents: asBigInt(timelineData.timelineFacets.totalEvents),
      startTs: timelineData.timelineFacets.startTs,
      endTs: timelineData.timelineFacets.endTs,
      eventTypes: timelineData.timelineFacets.eventTypes.map((item) => ({
        value: item.value,
        count: asBigInt(item.count),
      })),
      dataSources: timelineData.timelineFacets.dataSources.map((item) => ({
        value: item.value,
        count: asBigInt(item.count),
      })),
      histogram: timelineData.timelineFacets.histogram.map((bucket) => ({
        startTs: bucket.startTs,
        endTs: bucket.endTs,
        count: asBigInt(bucket.count),
      })),
    }),
  get_timeline_projection_status: () =>
    ok(GetTimelineProjectionStatusResponseSchema, {
      state: ProjectionState.COMPLETE,
      sources: [
        {
          dataSourceId: 'source-mock-e01',
          state: ProjectionState.COMPLETE,
          insertedEvents: asBigInt(mappedTimeline.length),
          updatedAt: '2026-10-10T11:40:00Z',
        },
      ],
    }),
  rebuild_timeline_projection: () =>
    ok(RebuildTimelineProjectionResponseSchema, {
      state: ProjectionState.COMPLETE,
      sources: [],
    }),

  // Artifacts
  get_artifact_families: () =>
    ok(GetArtifactFamiliesResponseSchema, {
      families: analysisData.artifactFamilyCounts.map((entry) => entry.family),
    }),
  get_artifact_family_counts: () =>
    ok(GetArtifactFamilyCountsResponseSchema, {
      counts: analysisData.artifactFamilyCounts.map((entry) => ({
        family: entry.family,
        count: asBigInt(entry.count),
      })),
    }),
  get_artifact_rows_request: (payload) => {
    const req = decode(GetArtifactRowsRequestSchema, payload);
    const items = req.family ? mappedArtifacts.filter((row) => row.artifactType === req.family) : mappedArtifacts;
    return ok(GetArtifactRowsResponseSchema, {
      total: asBigInt(items.length),
      items,
    });
  },
  get_artifact_by_id: () => ok(GetArtifactByIdResponseSchema, mappedArtifacts[0]),

  // Infrastructure
  list_linux_evidence_sets: () =>
    ok(LinuxEvidenceSetsResponseSchema, {
      items: [
        {
          importSetId: 'pve-set-001',
          name: 'PVE Cluster Production Set',
          state: 'ready',
          memberCount: 3,
          readyCount: 3,
          failedCount: 0,
        },
      ],
    }),
  get_linux_evidence_set_summary: () =>
    ok(LinuxEvidenceSetSummaryResponseSchema, {
      importSetId: 'pve-set-001',
      name: 'PVE Cluster Production Set',
      state: 'ready',
      memberCount: 1,
      readyCount: 1,
      failedCount: 0,
      capabilityLevel: 'proven',
      manifestDigest: 'sha256:9f84c2a1b3d4e5f6',
      members: [
        {
          memberIndex: 0,
          dataSourceId: 'source-mock-linux',
          sourceName: 'PVE evidence set',
          sourcePath: 'D:/mock-evidence/pve-cluster',
          sourceKind: 'logical_directory',
          importState: 'ready_metadata',
          hashStatus: 'completed',
          provenanceStatus: 'proven',
          hostname: 'pve-node-01',
          operatingSystem: 'Debian GNU/Linux',
          osVersion: '12 (bookworm)',
          kernelVersion: '6.8.4-2-pve',
          addresses: ['10.20.8.21'],
          roles: ['proxmox', 'ceph-mon'],
          services: ['pvedaemon', 'ceph-mon'],
          containers: [],
          diagnostics: [],
        },
      ],
      scopes: [],
      edges: [],
      derivedSources: [],
      mdraidArrays: [],
      diagnostics: [],
    }),
  get_infrastructure_graph: () =>
    ok(GetInfrastructureGraphResponseSchema, {
      nodes: platformData.infrastructureGraph.nodes.map((node) => ({
        id: node.id,
        domain: node.domain,
        kind: node.kind,
        name: node.name,
        status: node.status,
        confidence: node.confidence,
        sourceIds: ['source-mock-linux'],
        evidence: [],
        version: node.version,
      })),
      edges: platformData.infrastructureGraph.edges.map((edge) => ({
        sourceId: edge.sourceId,
        targetId: edge.targetId,
        relationKind: edge.relationKind,
        confidence: edge.confidence,
        evidence: [],
      })),
      networkFacts: [],
      networkDiagnostics: [],
    }),

  // Emulation
  list_emulation_sessions: () =>
    ok(ListSessionsResponseSchema, {
      items: [
        {
          sessionId: 'session-mock-001',
          dataSourceId: 'source-mock-e01',
          state: SessionState.RUNNING,
          logicalLength: 512_000_000_000n,
          guestPhase: GuestPhase.FILESYSTEM_MOUNTED,
          maintenanceMedia: true,
        },
      ],
    }),
  get_emulation_preflight: () =>
    ok(PreflightResponseSchema, {
      dataSourceId: 'source-mock-e01',
      recommendedBootRoute: BootRoute.RECOVERY_MEDIA,
      maintenanceToolAvailable: true,
      installs: [
        {
          partitionIndex: 1,
          platform: InstallPlatform.WINDOWS,
          osdataPresent: true,
          osdataEmpty: true,
          samPresent: true,
          utilmanBypassAvailable: true,
          bootRiskNotes: [],
        },
      ],
    }),
  get_emulation_bypass_accounts: () =>
    ok(BypassAccountsResponseSchema, {
      items: [
        { rid: 500, username: 'Administrator', disabled: false, lockedOut: false, hasPassword: true },
        { rid: 1001, username: 'Analyst', disabled: false, lockedOut: false, hasPassword: true },
      ],
    }),
  get_emulation_linux_accounts: () =>
    ok(LinuxAccountsResponseSchema, {
      items: [
        { username: 'root', hasPassword: true, locked: false },
        { username: 'ubuntu', hasPassword: true, locked: false },
      ],
    }),
  release_emulation: () =>
    ok(SessionResponseSchema, {
      sessionId: 'session-mock-001',
      dataSourceId: 'source-mock-e01',
      state: SessionState.RELEASED,
      logicalLength: 512_000_000_000n,
      guestPhase: GuestPhase.UNKNOWN,
      maintenanceMedia: false,
    }),

  // Reports
  get_report_history: () => ok(GetReportHistoryResponseSchema, { items: reportHistory }),
  export_report: () => ok(ExportReportResponseSchema, reportHistory[0]),
  save_report: () => ok(SaveReportResponseSchema, {}),

  // Application Logs
  read_application_logs: (payload) => {
    const req = decode(ReadLogsRequestSchema, payload);
    const info = sampleLogs.filter((entry) => entry.level === LogLevel.INFO);
    const warning = sampleLogs.filter((entry) => entry.level === LogLevel.WARNING);
    const error = sampleLogs.filter((entry) => entry.level === LogLevel.ERROR);
    const cursor = req.cursors[0] ?? '';
    return ok(ReadLogsResponseSchema, {
      pages: [
        {
          level: LogLevel.INFO,
          records: info,
          forwardCursor: cursor,
          backwardCursor: '',
          hasMore: false,
          gap: false,
          emitted: asBigInt(info.length),
          evicted: 0n,
          truncated: 0n,
          fileDropped: 0n,
        },
        {
          level: LogLevel.WARNING,
          records: warning,
          forwardCursor: '',
          backwardCursor: '',
          hasMore: false,
          gap: false,
          emitted: asBigInt(warning.length),
          evicted: 0n,
          truncated: 0n,
          fileDropped: 0n,
        },
        {
          level: LogLevel.ERROR,
          records: error,
          forwardCursor: '',
          backwardCursor: '',
          hasMore: false,
          gap: false,
          emitted: asBigInt(error.length),
          evicted: 0n,
          truncated: 0n,
          fileDropped: 0n,
        },
      ],
      writer: { failedRecords: 0n },
    });
  },
  get_application_log: () => ok(GetLogResponseSchema, sampleLogs[0]),
  reopen_application_log_writer: () => ok(ReopenLogWriterResponseSchema, { failedRecords: 0n }),

  // Settings / MCP / Update
  get_app_settings: () => ok(GetSettingsResponseSchema, currentSettings),
  save_app_settings: (payload) => {
    const req = decode(SaveSettingsRequestSchema, payload);
    if (req.settings) {
      currentSettings = {
        ...currentSettings,
        ...req.settings,
        maxImportWorkers: req.settings.maxImportWorkers ?? currentSettings.maxImportWorkers,
        maxAnalysisWorkers: req.settings.maxAnalysisWorkers ?? currentSettings.maxAnalysisWorkers,
        activeResourcePolicy: req.settings.activeResourcePolicy
          ? {
              profile: req.settings.activeResourcePolicy.profile,
              rootBytes: req.settings.activeResourcePolicy.rootBytes,
              residentTargetBytes: req.settings.activeResourcePolicy.residentTargetBytes,
            }
          : currentSettings.activeResourcePolicy,
      };
    }
    return ok(SaveSettingsResponseSchema, currentSettings);
  },
  get_mcp_host_status: () =>
    ok(HostStatusResponseSchema, {
      running: mcpSettings.enabled,
      endpoint: `http://${mcpSettings.bindHost}:${mcpSettings.port}/mcp`,
      settings: mcpSettings,
    }),
  set_mcp_host_settings: (payload) => {
    const req = decode(SetHostSettingsRequestSchema, payload);
    if (req.settings) mcpSettings = { ...mcpSettings, ...req.settings };
    return ok(HostStatusResponseSchema, {
      running: mcpSettings.enabled,
      endpoint: `http://${mcpSettings.bindHost}:${mcpSettings.port}/mcp`,
      settings: mcpSettings,
    });
  },
  list_mcp_host_tools: () =>
    ok(ListHostToolsResponseSchema, {
      items: [
        {
          name: 'search_files',
          description: 'Search indexed files across the active case',
          inputSchema: attributeInput({ type: 'object', properties: { query: { type: 'string' } } }),
          outputSchema: attributeInput({ type: 'object' }),
          readOnly: true,
          destructive: false,
        },
        {
          name: 'query_timeline',
          description: 'Query correlated timeline events inside the active case',
          inputSchema: attributeInput({ type: 'object', properties: { limit: { type: 'number' } } }),
          outputSchema: attributeInput({ type: 'object' }),
          readOnly: true,
          destructive: false,
        },
      ],
    }),
  call_mcp_host_tool: (payload) => {
    const req = decode(CallHostToolRequestSchema, payload);
    if (req.name === 'forensics.get_mcp_metrics') {
      return ok(CallHostToolResponseSchema, {
        outcome: {
          case: 'metrics',
          value: {
            running: mcpSettings.enabled,
            activeRequests: 0,
            queuedRequests: 0,
            totalCalls: 42n,
            successfulCalls: 41n,
            failedCalls: 1n,
            cancelledCalls: 0n,
            totalDurationMs: 1260n,
            averageDurationMs: 30n,
            currentRssMb: 312n,
            peakRssMb: 428n,
          },
        },
      });
    }
    if (req.name === 'forensics.list_jobs') {
      return ok(CallHostToolResponseSchema, {
        outcome: {
          case: 'value',
          value: attributeInput([
            {
              id: 'job-mock-import',
              name: 'Evidence import',
              scope: 'source-mock-android',
              progress: 64,
              status: 'JOB_STATUS_RUNNING',
              detail: 'Enumerating ext4 metadata',
              warningCount: 1,
              skippedCount: 0,
              failedCount: 0,
              partial: true,
            },
          ]),
        },
      });
    }
    return ok(CallHostToolResponseSchema, {
      outcome: { case: 'value', value: attributeInput({ ok: true, count: 3 }) },
    });
  },
  get_app_update_info: () =>
    ok(UpdateInfoResponseSchema, {
      currentVersion: '0.1.1',
      configured: false,
      portable: true,
    }),
  check_app_update: () =>
    ok(UpdateInfoResponseSchema, {
      currentVersion: '0.1.1',
      configured: false,
      portable: true,
    }),
};
