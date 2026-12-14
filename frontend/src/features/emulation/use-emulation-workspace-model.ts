import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { openDialog as openPlatformDialog, singleDialogPath } from '@/lib/platform/dialog';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCurrentCase, useDataSources } from '@/lib/query/case-session';
import { EMULATION_SESSIONS_QUERY_KEY } from '@/features/emulation/query-keys';
import {
  applyEmulationBypass,
  applyEmulationLinuxBypass,
  cleanupEmulationOsdata,
  getEmulationBypassAccounts,
  getEmulationLinuxAccounts,
  getEmulationPreflight,
  inspectEmulationLinuxBypass,
  installEmulationEfiFallback,
  launchEmulation,
  listEmulationSessions,
  prepareEmulation,
  repairEmulationFsJournals,
  releaseEmulation,
} from '@/lib/api/emulation';
import { errorMessage } from '@/lib/errors';
import { dataSourceQualifiedName } from '@/lib/data-source-utils';
import { shouldReleaseOnBypassError } from '@/features/emulation/linux-bypass-policy';
import { useCapabilityMatrix } from '@/features/capability/hooks';
import { isSourceCapabilityEligible } from '@/features/capability/gating';
import { CapabilityKind } from '@/types/models';
import {
  EmulationState,
  EmulationNetworkMode,
  EmulationBypassAction,
  EmulationInstallPlatform,
  EmulationFsVolumeState,
  EmulationOsdataCleanupState,
  EmulationLinuxBypassStatus,
} from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { OptionsSchema } from '@/gen/proto/meow/emulation/v1/emulation_pb';
import type { CapabilityMatrix } from '@/types/models';
import type {
  DataSourceSummary,
  EmulationBypassAccount,
  EmulationLinuxAccount,
  EmulationLinuxBypassInspection,
  EmulationLinuxBypassResult,
  EmulationOptions,
  EmulationPreflight,
  EmulationSessionStatus,
} from '@/types/models';

const ACTIVE_STATES = new Set<EmulationState>([
  EmulationState.DESCRIPTOR_READY,
  EmulationState.RUNNING,
  EmulationState.QUIESCING,
]);

export interface EmulationSourceView {
  id: string;
  name: string;
  kind: string;
  platform: string;
  partitionCount: number;
  evidenceSize?: bigint;
}

export interface EmulationSessionView extends EmulationSessionStatus {
  sourceName: string;
  active: boolean;
  releasable: boolean;
}

export interface LinuxBypassOutcomeView {
  result: EmulationLinuxBypassResult;
  inspection?: EmulationLinuxBypassInspection;
}

export interface EmulationWorkspaceModel {
  caseLoaded: boolean;
  hasCase: boolean;
  caseName?: string;
  loading: boolean;
  sourceOptions: EmulationSourceView[];
  selectedSourceId: string;
  selectedSource?: EmulationSourceView;
  selectSource: (sourceId: string) => void;
  preflight?: EmulationPreflight;
  preflightLoading: boolean;
  sourceLayoutHint?: string;
  recoveryIsoPath: string;
  recoveryMediaAvailable: boolean;
  bootRoute: 'recoveryMedia' | 'directSystem';
  pickRecoveryIso: () => Promise<void>;
  clearRecoveryIso: () => void;
  options: EmulationOptions;
  toggleOption: (key: 'clipboard' | 'timeSync') => void;
  selectNetworkMode: (mode: EmulationNetworkMode) => void;
  setResourceValue: (key: 'processorCount' | 'memoryMib', value: number) => void;
  osdataCleanupPartitions: number[];
  cleanupOsdata: boolean;
  toggleCleanupOsdata: () => void;
  needsEfiFallback: boolean;
  installEfiFallback: boolean;
  toggleInstallEfiFallback: () => void;
  needsFsRepair: boolean;
  repairFilesystems: boolean;
  toggleRepairFilesystems: () => void;
  bypassPartition?: number;
  selectBypassPartition: (partition?: number) => void;
  bypassIsLinux: boolean;
  bypassAccounts: EmulationBypassAccount[];
  bypassAccountsLoading: boolean;
  bypassRid?: number;
  selectBypassRid: (rid?: number) => void;
  bypassAction: EmulationBypassAction;
  selectBypassAction: (action: EmulationBypassAction) => void;
  linuxAccounts: EmulationLinuxAccount[];
  linuxAccountsLoading: boolean;
  linuxAccountsError?: string;
  linuxUsername?: string;
  selectLinuxUsername: (username?: string) => void;
  linuxBypassOutcome?: LinuxBypassOutcomeView;
  bypassOutcomeBusy: boolean;
  launchWithoutBypass: () => Promise<void>;
  releasePreparedBypassSession: () => Promise<void>;
  sessions: EmulationSessionView[];
  metrics: {
    sourceCount: number;
    activeCount: number;
    runningCount: number;
    failedCount: number;
  };
  canStart: boolean;
  starting: boolean;
  releasingSessionId?: string;
  refreshing: boolean;
  error?: string;
  start: () => Promise<void>;
  release: (sessionId: string) => Promise<void>;
  refresh: () => Promise<void>;
  directBootConfirmationOpen: boolean;
  cancelDirectBoot: () => void;
  confirmDirectBoot: () => Promise<void>;
}

function isActiveSession(session: EmulationSessionStatus): boolean {
  return ACTIVE_STATES.has(session.state);
}

function isEmulationSource(source: DataSourceSummary, matrix: CapabilityMatrix | undefined): boolean {
  const kindOk = ['e01', 'raw', 'md_raid', 'lvm_logical_volume'].includes(source.kind);
  if (!kindOk) {
    return false;
  }
  return isSourceCapabilityEligible(matrix, source.id, CapabilityKind.CATALOG);
}

function toSourceView(source: DataSourceSummary): EmulationSourceView {
  return {
    id: source.id,
    name: dataSourceQualifiedName(source),
    kind: source.kind.toUpperCase(),
    platform: source.platform.toUpperCase(),
    partitionCount: source.partitions?.length ?? 0,
    evidenceSize: source.evidenceSize,
  };
}

export function useEmulationWorkspaceModel(): EmulationWorkspaceModel {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const dataSourcesQuery = useDataSources();
  const { data: capabilityMatrix } = useCapabilityMatrix();
  const [selectedSourceId, setSelectedSourceId] = useState('');
  const [recoveryIsoPath, setRecoveryIsoPath] = useState('');
  const [options, setOptions] = useState<EmulationOptions>(
    create(OptionsSchema, {
      networkMode: EmulationNetworkMode.OFF,
      clipboard: false,
      timeSync: false,
      processorCount: 2,
      memoryMib: 4096,
    }),
  );
  const [bypassPartition, setBypassPartition] = useState<number | undefined>(undefined);
  const [bypassRid, setBypassRid] = useState<number | undefined>(undefined);
  const [bypassAction, setBypassAction] = useState<EmulationBypassAction>(EmulationBypassAction.CLEAR_PASSWORD);
  const [linuxUsername, setLinuxUsername] = useState<string | undefined>(undefined);
  const [cleanupOsdata, setCleanupOsdata] = useState(true);
  const [installEfiFallback, setInstallEfiFallback] = useState(true);
  const [repairFilesystems, setRepairFilesystems] = useState(true);
  const [directBootConfirmationOpen, setDirectBootConfirmationOpen] = useState(false);
  const [linuxBypassOutcome, setLinuxBypassOutcome] = useState<LinuxBypassOutcomeView | undefined>(undefined);
  const sessionsQuery = useQuery({
    queryKey: [...EMULATION_SESSIONS_QUERY_KEY, caseId],
    queryFn: () => listEmulationSessions(caseId!),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
    refetchInterval: (query) => (query.state.data?.some(isActiveSession) ? 1500 : false),
    retry: false,
  });
  const sourceOptions = useMemo(
    () =>
      (dataSourcesQuery.data ?? []).filter((source) => isEmulationSource(source, capabilityMatrix)).map(toSourceView),
    [dataSourcesQuery.data, capabilityMatrix],
  );

  useEffect(() => {
    if (!sourceOptions.some((source) => source.id === selectedSourceId)) {
      setSelectedSourceId(sourceOptions[0]?.id ?? '');
    }
  }, [selectedSourceId, sourceOptions]);

  const preflightQuery = useQuery({
    queryKey: ['emulation', 'preflight', currentCase.data?.id ?? null, selectedSourceId],
    queryFn: () => getEmulationPreflight(caseId!, selectedSourceId),
    enabled: Boolean(caseId && selectedSourceId),
    staleTime: Infinity,
    gcTime: Infinity,
    refetchOnReconnect: false,
    retry: false,
  });
  const bypassIsLinux =
    (preflightQuery.data?.installs ?? []).find((install) => install.partitionIndex === bypassPartition)?.platform ===
    EmulationInstallPlatform.LINUX;
  const bypassAccountsQuery = useQuery({
    queryKey: ['emulation', 'bypass-accounts', currentCase.data?.id ?? null, selectedSourceId, bypassPartition],
    queryFn: () => getEmulationBypassAccounts(caseId!, selectedSourceId, bypassPartition!),
    enabled: Boolean(caseId && selectedSourceId) && bypassPartition !== undefined && !bypassIsLinux,
    retry: false,
  });
  const linuxAccountsQuery = useQuery({
    queryKey: ['emulation', 'linux-accounts', currentCase.data?.id ?? null, selectedSourceId, bypassPartition],
    queryFn: () => getEmulationLinuxAccounts(caseId!, selectedSourceId, bypassPartition!),
    enabled: Boolean(caseId && selectedSourceId) && bypassPartition !== undefined && bypassIsLinux,
    retry: false,
  });

  useEffect(() => {
    setBypassPartition(undefined);
    setBypassRid(undefined);
    setLinuxUsername(undefined);
    setCleanupOsdata(true);
    setInstallEfiFallback(true);
    setRepairFilesystems(true);
    setLinuxBypassOutcome(undefined);
  }, [caseId, selectedSourceId]);

  useEffect(() => {
    setBypassRid(undefined);
    setLinuxUsername(undefined);
  }, [bypassPartition]);

  const invalidateSessions = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: EMULATION_SESSIONS_QUERY_KEY });
  }, [queryClient]);
  const osdataCleanupPartitions = useMemo(
    () =>
      (preflightQuery.data?.installs ?? [])
        .filter((install) => install.osdataPresent)
        .map((install) => install.partitionIndex),
    [preflightQuery.data],
  );
  const needsEfiFallback = useMemo(
    () =>
      (preflightQuery.data?.installs ?? []).some((install) =>
        (install.bootRiskNotes ?? []).includes('no-efi-fallback'),
      ),
    [preflightQuery.data],
  );
  const needsFsRepair = useMemo(
    () =>
      (preflightQuery.data?.installs ?? []).some((install) =>
        (install.bootRiskNotes ?? []).some((note) => note === 'xfs-log-dirty' || note === 'ext4-journal-dirty'),
      ),
    [preflightQuery.data],
  );
  const selectedSource = sourceOptions.find((source) => source.id === selectedSourceId);
  const isLinuxSource = selectedSource?.platform === 'LINUX';
  const selectedRecoveryIsoPath = isLinuxSource ? '' : recoveryIsoPath;
  const preflightReady =
    Boolean(selectedSourceId) && preflightQuery.isSuccess && preflightQuery.data?.dataSourceId === selectedSourceId;
  const linuxBypassReady =
    bypassPartition === undefined ||
    !bypassIsLinux ||
    (!linuxAccountsQuery.isFetching &&
      !linuxAccountsQuery.error &&
      Boolean(linuxUsername) &&
      linuxAccountsQuery.data?.some((account) => account.username === linuxUsername));
  const sourceBootPolicy = derivedBootPolicy(preflightQuery.data, Boolean(selectedRecoveryIsoPath));
  const startMutation = useMutation({
    mutationFn: async (allowDirectBoot: boolean) => {
      if (!selectedSourceId) {
        throw new Error(t('emulationPage.errors.sourceRequired'));
      }
      if (!preflightReady) {
        throw new Error(t('emulationPage.errors.preflightRequired'));
      }
      if (!sourceBootPolicy.allowed) {
        throw new Error(t(sourceBootPolicy.hintKey ?? 'emulationPage.errors.preflightRequired'));
      }
      if (!linuxBypassReady) {
        throw new Error(t('emulationPage.errors.linuxAccountRequired'));
      }
      const prepared = await prepareEmulation({
        caseId,
        dataSourceId: selectedSourceId,
        recoveryIsoPath: selectedRecoveryIsoPath || undefined,
        allowDirectBoot,
        options,
      });
      try {
        if (isLinuxSource && needsFsRepair && repairFilesystems) {
          const repair = await repairEmulationFsJournals(caseId!, prepared.sessionId);
          if (repair.items.some((item) => item.state === EmulationFsVolumeState.UNSUPPORTED)) {
            await releaseEmulation(caseId!, prepared.sessionId).catch(() => undefined);
            throw new Error(t('emulationPage.errors.fsRepairUnsupported'));
          }
        }
        if (cleanupOsdata) {
          for (const partitionIndex of osdataCleanupPartitions) {
            const cleanup = await cleanupEmulationOsdata({
              caseId,
              sessionId: prepared.sessionId,
              partitionIndex,
            });
            if (cleanup.state === EmulationOsdataCleanupState.REFUSED_NON_EMPTY) {
              await releaseEmulation(caseId!, prepared.sessionId).catch(() => undefined);
              throw new Error(t('emulationPage.errors.osdataNonEmpty'));
            }
          }
        }
        if (bypassIsLinux && bypassPartition !== undefined && linuxUsername) {
          const inspection = await inspectEmulationLinuxBypass({
            caseId,
            sessionId: prepared.sessionId,
            partitionIndex: bypassPartition,
          });
          const bypassResult = await applyEmulationLinuxBypass({
            caseId,
            sessionId: prepared.sessionId,
            partitionIndex: bypassPartition,
            username: linuxUsername,
          });
          if (bypassResult.status === EmulationLinuxBypassStatus.UNAVAILABLE) {
            setLinuxBypassOutcome({
              result: bypassResult,
              inspection,
            });
            return;
          }
        } else if (bypassRid !== undefined && bypassPartition !== undefined) {
          await applyEmulationBypass({
            caseId,
            sessionId: prepared.sessionId,
            partitionIndex: bypassPartition,
            rid: bypassRid,
            action: bypassAction,
          });
        }
        if (isLinuxSource && needsEfiFallback && installEfiFallback) {
          try {
            await installEmulationEfiFallback(caseId!, prepared.sessionId);
          } catch (error) {
            await releaseEmulation(caseId!, prepared.sessionId).catch(() => undefined);
            throw error;
          }
        }
        return await launchEmulation(caseId!, prepared.sessionId);
      } catch (error) {
        // Only overlay poisoning, fatal transport failures and session-state
        // errors may release the prepared session; every other failure keeps it
        // alive so the investigator can choose another client action.
        if (shouldReleaseOnBypassError(error)) {
          await releaseEmulation(caseId!, prepared.sessionId).catch(() => undefined);
        }
        throw error;
      }
    },
    onSuccess: invalidateSessions,
  });
  const releaseMutation = useMutation({
    mutationFn: (sessionId: string) => releaseEmulation(caseId!, sessionId),
    onSuccess: invalidateSessions,
  });
  const launchPreparedMutation = useMutation({
    mutationFn: async () => {
      const outcome = linuxBypassOutcome;
      if (!outcome) {
        throw new Error(t('emulationPage.errors.bypassOutcomeMissing'));
      }
      const launched = await launchEmulation(caseId!, outcome.result.sessionId);
      setLinuxBypassOutcome(undefined);
      return launched;
    },
    onSuccess: invalidateSessions,
  });
  const sessions = useMemo<EmulationSessionView[]>(() => {
    const sourceNames = new Map(sourceOptions.map((source) => [source.id, source.name]));
    return (sessionsQuery.data ?? [])
      .map((session) => ({
        ...session,
        sourceName: sourceNames.get(session.dataSourceId) ?? session.dataSourceId,
        active: isActiveSession(session),
        releasable: session.state !== EmulationState.RELEASED,
      }))
      .sort(
        (left, right) =>
          Number(right.active) - Number(left.active) ||
          left.sourceName.localeCompare(right.sourceName) ||
          left.sessionId.localeCompare(right.sessionId),
      );
  }, [sessionsQuery.data, sourceOptions]);
  const activeSourceIds = useMemo(
    () => new Set(sessions.filter((session) => session.active).map((session) => session.dataSourceId)),
    [sessions],
  );
  const combinedError =
    currentCase.error ??
    dataSourcesQuery.error ??
    sessionsQuery.error ??
    preflightQuery.error ??
    startMutation.error ??
    launchPreparedMutation.error ??
    releaseMutation.error;

  const pickRecoveryIso = useCallback(async () => {
    if (isLinuxSource) return;
    const selected = await openPlatformDialog({
      directory: false,
      multiple: false,
      filters: [{ name: 'WinPE ISO', extensions: ['iso'] }],
    });
    const path = singleDialogPath(selected);
    if (path) setRecoveryIsoPath(path);
  }, [isLinuxSource]);
  const clearRecoveryIso = useCallback(() => setRecoveryIsoPath(''), []);
  const toggleOption = useCallback((key: 'clipboard' | 'timeSync') => {
    setOptions((current) => ({ ...current, [key]: !current[key] }));
  }, []);
  const selectNetworkMode = useCallback((networkMode: EmulationNetworkMode) => {
    setOptions((current) => ({ ...current, networkMode }));
  }, []);
  const setResourceValue = useCallback((key: 'processorCount' | 'memoryMib', value: number) => {
    setOptions((current) => ({
      ...current,
      [key]: Number.isFinite(value) ? Math.max(0, Math.floor(value)) : current[key],
    }));
  }, []);
  const toggleCleanupOsdata = useCallback(() => {
    setCleanupOsdata((current) => !current);
  }, []);
  const toggleInstallEfiFallback = useCallback(() => {
    setInstallEfiFallback((current) => !current);
  }, []);
  const toggleRepairFilesystems = useCallback(() => {
    setRepairFilesystems((current) => !current);
  }, []);
  const start = useCallback(async () => {
    const allowDirectBoot = selectedRecoveryIsoPath.length === 0;
    if (allowDirectBoot) {
      setDirectBootConfirmationOpen(true);
      return;
    }
    await startMutation.mutateAsync(allowDirectBoot);
  }, [selectedRecoveryIsoPath, startMutation]);
  const cancelDirectBoot = useCallback(() => setDirectBootConfirmationOpen(false), []);
  const confirmDirectBoot = useCallback(async () => {
    setDirectBootConfirmationOpen(false);
    await startMutation.mutateAsync(true);
  }, [startMutation]);
  const release = useCallback(
    async (sessionId: string) => {
      await releaseMutation.mutateAsync(sessionId);
    },
    [releaseMutation],
  );
  const refresh = useCallback(async () => {
    await Promise.all([dataSourcesQuery.refetch(), sessionsQuery.refetch(), preflightQuery.refetch()]);
  }, [dataSourcesQuery, sessionsQuery, preflightQuery]);
  const launchWithoutBypass = useCallback(async () => {
    await launchPreparedMutation.mutateAsync();
  }, [launchPreparedMutation]);
  const releasePreparedBypassSession = useCallback(async () => {
    const outcome = linuxBypassOutcome;
    if (!outcome) return;
    await releaseMutation.mutateAsync(outcome.result.sessionId);
    setLinuxBypassOutcome(undefined);
  }, [linuxBypassOutcome, releaseMutation]);

  return {
    caseLoaded: currentCase.isSuccess,
    hasCase: Boolean(currentCase.data),
    caseName: currentCase.data?.name,
    loading: currentCase.isLoading || dataSourcesQuery.isLoading || sessionsQuery.isLoading,
    sourceOptions,
    selectedSourceId,
    selectedSource,
    selectSource: setSelectedSourceId,
    preflight: preflightQuery.data,
    preflightLoading: preflightQuery.isFetching,
    sourceLayoutHint: sourceBootPolicy.hintKey ? t(sourceBootPolicy.hintKey) : undefined,
    recoveryIsoPath: selectedRecoveryIsoPath,
    recoveryMediaAvailable: !isLinuxSource,
    bootRoute: selectedRecoveryIsoPath ? 'recoveryMedia' : 'directSystem',
    pickRecoveryIso,
    clearRecoveryIso,
    options,
    toggleOption,
    selectNetworkMode,
    setResourceValue,
    osdataCleanupPartitions,
    cleanupOsdata,
    toggleCleanupOsdata,
    needsEfiFallback,
    installEfiFallback,
    toggleInstallEfiFallback,
    needsFsRepair,
    repairFilesystems,
    toggleRepairFilesystems,
    bypassPartition,
    selectBypassPartition: setBypassPartition,
    bypassIsLinux,
    bypassAccounts: bypassAccountsQuery.data ?? [],
    bypassAccountsLoading: bypassAccountsQuery.isFetching,
    bypassRid,
    selectBypassRid: setBypassRid,
    bypassAction,
    selectBypassAction: setBypassAction,
    linuxAccounts: linuxAccountsQuery.data ?? [],
    linuxAccountsLoading: linuxAccountsQuery.isFetching,
    linuxAccountsError: linuxAccountsQuery.error
      ? errorMessage(linuxAccountsQuery.error, t('emulationPage.errors.operationFailed'))
      : undefined,
    linuxUsername,
    selectLinuxUsername: setLinuxUsername,
    linuxBypassOutcome,
    bypassOutcomeBusy: launchPreparedMutation.isPending || releaseMutation.isPending,
    launchWithoutBypass,
    releasePreparedBypassSession,
    sessions,
    metrics: {
      sourceCount: sourceOptions.length,
      activeCount: sessions.filter((session) => session.active).length,
      runningCount: sessions.filter((session) => session.state === EmulationState.RUNNING).length,
      failedCount: sessions.filter((session) => session.state === EmulationState.FAILED_CLEANUP_PENDING).length,
    },
    canStart:
      Boolean(selectedSourceId) &&
      preflightReady &&
      sourceBootPolicy.allowed &&
      Boolean(linuxBypassReady) &&
      !activeSourceIds.has(selectedSourceId) &&
      !startMutation.isPending &&
      !releaseMutation.isPending &&
      !linuxBypassOutcome,
    starting: startMutation.isPending,
    releasingSessionId: releaseMutation.isPending ? releaseMutation.variables : undefined,
    refreshing: dataSourcesQuery.isFetching || sessionsQuery.isFetching,
    error: combinedError ? errorMessage(combinedError, t('emulationPage.errors.operationFailed')) : undefined,
    start,
    release,
    refresh,
    directBootConfirmationOpen,
    cancelDirectBoot,
    confirmDirectBoot,
  };
}
import { derivedBootPolicy } from '@/features/emulation/derived-boot-policy';
