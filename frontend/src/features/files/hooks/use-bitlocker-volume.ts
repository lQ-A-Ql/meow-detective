import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
import i18n from '@/i18n';
import {
  forgetPersistedBitLockerKey,
  cancelBitLockerDictionaryAttack,
  getBitLockerDictionaryAttackStatus,
  importUnlockedBitLockerCatalog,
  inspectBitLockerVolume,
  lockBitLockerVolume,
  restorePersistedBitLockerKey,
  startBitLockerDictionaryAttack,
  unlockBitLockerWithPassword,
  unlockBitLockerWithRecoveryPassword,
  unlockBitLockerWithMemoryImage,
} from '@/lib/api/bitlocker';
import { isApiErrorDto } from '@/lib/errors';
import { openDialog, singleDialogPath } from '@/lib/platform/dialog';
import type {
  BitLockerCatalogImport,
  BitLockerDictionaryAttack,
  BitLockerDictionaryBackend,
  BitLockerVolumeStatus,
} from '@/types/models';
import type { BitLockerTarget } from '@/features/files/bitlocker';
import { bitLockerQueryKey } from '@/features/files/bitlocker';

export type BitLockerUnlockMethod = 'password' | 'recoveryPassword';
export type BitLockerCatalogImportPhase = 'catalog' | 'refreshing';

export interface BitLockerCatalogImportLifecycle {
  phase: BitLockerCatalogImportPhase;
  startedAt: number;
}

export interface BitLockerVolumeModel {
  status?: BitLockerVolumeStatus;
  catalog?: BitLockerCatalogImport;
  loading: boolean;
  unlocking: boolean;
  memoryUnlocking: boolean;
  importing: boolean;
  dictionaryAttack?: BitLockerDictionaryAttack;
  dictionaryAttacking: boolean;
  dictionaryCancelling: boolean;
  catalogImport?: BitLockerCatalogImportLifecycle;
  error?: string;
  inspect: () => Promise<void>;
  unlock: (method: BitLockerUnlockMethod, credential: string) => Promise<boolean>;
  unlockFromMemoryImage: () => Promise<boolean>;
  restore: () => Promise<boolean>;
  importCatalog: () => Promise<boolean>;
  lock: () => Promise<boolean>;
  forget: () => Promise<boolean>;
  startDictionaryAttack: (backend?: BitLockerDictionaryBackend) => Promise<boolean>;
  cancelDictionaryAttack: () => Promise<boolean>;
}

function safeErrorMessage(error: unknown): string {
  if (isApiErrorDto(error)) {
    return error.message;
  }
  return i18n.t('fileBrowser.inspector.bitlocker.error');
}

const CATALOG_QUERY_KEYS = [
  ['files', 'tree'],
  ['files', 'rows'],
  ['files', 'rows-page'],
  ['files', 'children'],
  ['files', 'children-page'],
] as const;

async function refreshFileCatalogQueries(queryClient: ReturnType<typeof useQueryClient>) {
  await Promise.all(CATALOG_QUERY_KEYS.map((queryKey) => queryClient.invalidateQueries({ queryKey })));
}

export function useBitLockerVolumeModel(target?: BitLockerTarget): BitLockerVolumeModel {
  const queryClient = useQueryClient();
  const [status, setStatus] = useState<BitLockerVolumeStatus>();
  const [catalog, setCatalog] = useState<BitLockerCatalogImport>();
  const [loading, setLoading] = useState(false);
  const [unlocking, setUnlocking] = useState(false);
  const [memoryUnlocking, setMemoryUnlocking] = useState(false);
  const [importing, setImporting] = useState(false);
  const [dictionaryAttack, setDictionaryAttack] = useState<BitLockerDictionaryAttack>();
  const [dictionaryCancelling, setDictionaryCancelling] = useState(false);
  const [catalogImport, setCatalogImport] = useState<BitLockerCatalogImportLifecycle>();
  const [error, setError] = useState<string>();

  // Each inspect run owns an epoch: a response for a partition the investigator has
  // already navigated away from must not overwrite the newly selected volume's status.
  const inspectEpochRef = useRef(0);

  const inspect = useCallback(async () => {
    if (!target) {
      return;
    }
    const epoch = inspectEpochRef.current + 1;
    inspectEpochRef.current = epoch;
    const isCurrent = () => inspectEpochRef.current === epoch;
    setLoading(true);
    setError(undefined);
    try {
      const next = await queryClient.fetchQuery({
        queryKey: bitLockerQueryKey(target, 'volume'),
        queryFn: () => inspectBitLockerVolume(target.sourceRevision, target.partitionIndex),
        staleTime: 0,
      });
      if (!isCurrent()) {
        return;
      }
      setStatus(next);
    } catch (reason) {
      if (!isCurrent()) {
        return;
      }
      setError(safeErrorMessage(reason));
    } finally {
      if (isCurrent()) {
        setLoading(false);
      }
    }
  }, [queryClient, target]);

  useEffect(() => {
    setStatus(undefined);
    setCatalog(undefined);
    setCatalogImport(undefined);
    setImporting(false);
    setUnlocking(false);
    setMemoryUnlocking(false);
    setDictionaryAttack(undefined);
    setDictionaryCancelling(false);
    setError(undefined);
    if (target) {
      void inspect();
      const epoch = inspectEpochRef.current;
      void queryClient
        .fetchQuery({
          queryKey: bitLockerQueryKey(target, 'dictionary'),
          queryFn: () => getBitLockerDictionaryAttackStatus(target.sourceRevision, target.partitionIndex),
          staleTime: 0,
        })
        .then((next) => {
          if (inspectEpochRef.current === epoch) setDictionaryAttack(next ?? undefined);
        })
        .catch((reason: unknown) => {
          if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
        });
    }
    return () => {
      inspectEpochRef.current += 1;
    };
  }, [inspect, queryClient, target]);

  // Polling only depends on the attack phase: every status poll replaces the
  // `dictionaryAttack` object, so depending on the object itself would tear down
  // and restart the interval on each poll.
  const dictionaryAttackPhase = dictionaryAttack?.phase;
  const dictionaryTaskId = dictionaryAttack?.taskId;

  useEffect(() => {
    if (
      !target ||
      !dictionaryTaskId ||
      !dictionaryAttackPhase ||
      !['queued', 'running', 'cancelling'].includes(dictionaryAttackPhase)
    ) {
      return;
    }
    let active = true;
    const poll = async () => {
      try {
        const next = await queryClient.fetchQuery({
          queryKey: bitLockerQueryKey(target, 'dictionary'),
          queryFn: () => getBitLockerDictionaryAttackStatus(target.sourceRevision, target.partitionIndex),
          staleTime: 0,
        });
        if (!active) {
          return;
        }
        setDictionaryAttack(next ?? undefined);
        if (next?.phase === 'found') {
          await inspect();
        }
      } catch (reason) {
        if (active) {
          setError(safeErrorMessage(reason));
        }
      }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 750);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [dictionaryAttackPhase, dictionaryTaskId, inspect, queryClient, target]);

  const unlock = useCallback(
    async (method: BitLockerUnlockMethod, credential: string) => {
      if (!target || !credential) {
        return false;
      }
      setUnlocking(true);
      setError(undefined);
      const epoch = inspectEpochRef.current;
      try {
        const next =
          method === 'password'
            ? await unlockBitLockerWithPassword(target.sourceRevision, target.partitionIndex, credential)
            : await unlockBitLockerWithRecoveryPassword(target.sourceRevision, target.partitionIndex, credential);
        if (inspectEpochRef.current !== epoch) return false;
        setStatus(next);
        return true;
      } catch (reason) {
        if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
        return false;
      } finally {
        if (inspectEpochRef.current === epoch) setUnlocking(false);
      }
    },
    [target],
  );

  const restore = useCallback(async () => {
    if (!target) {
      return false;
    }
    setLoading(true);
    setError(undefined);
    const epoch = inspectEpochRef.current;
    try {
      const next = await restorePersistedBitLockerKey(target.sourceRevision, target.partitionIndex);
      if (inspectEpochRef.current !== epoch) return false;
      setStatus(next);
      return true;
    } catch (reason) {
      if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
      return false;
    } finally {
      if (inspectEpochRef.current === epoch) setLoading(false);
    }
  }, [target]);

  const unlockFromMemoryImage = useCallback(async () => {
    if (!target) {
      return false;
    }
    setError(undefined);
    const epoch = inspectEpochRef.current;
    try {
      const memoryImagePath = singleDialogPath(
        await openDialog({
          multiple: false,
          directory: false,
          filters: [{ name: 'Windows memory image', extensions: ['mem', 'raw', 'dmp', 'bin'] }],
        }),
      );
      if (!memoryImagePath) {
        return false;
      }
      if (inspectEpochRef.current !== epoch) return false;
      setMemoryUnlocking(true);
      const next = await unlockBitLockerWithMemoryImage(target.sourceRevision, target.partitionIndex, memoryImagePath);
      if (inspectEpochRef.current !== epoch) return false;
      setStatus(next);
      return true;
    } catch (reason) {
      if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
      return false;
    } finally {
      if (inspectEpochRef.current === epoch) setMemoryUnlocking(false);
    }
  }, [target]);

  const importCatalog = useCallback(async () => {
    if (!target) {
      return false;
    }
    const epoch = inspectEpochRef.current;
    const isCurrent = () => inspectEpochRef.current === epoch;
    const startedAt = Date.now();
    setImporting(true);
    setCatalogImport({ phase: 'catalog', startedAt });
    setError(undefined);
    try {
      const result = await importUnlockedBitLockerCatalog(target.sourceRevision, target.partitionIndex);
      if (!isCurrent()) return false;
      setCatalogImport({ phase: 'refreshing', startedAt });
      await refreshFileCatalogQueries(queryClient);
      if (!isCurrent()) return false;
      setCatalog(result);
      setStatus(result.volume);
      return true;
    } catch (reason) {
      if (isCurrent()) setError(safeErrorMessage(reason));
      return false;
    } finally {
      if (isCurrent()) {
        setCatalogImport(undefined);
        setImporting(false);
      }
    }
  }, [queryClient, target]);

  const lock = useCallback(async () => {
    if (!target) {
      return false;
    }
    setLoading(true);
    setError(undefined);
    const epoch = inspectEpochRef.current;
    try {
      const next = await lockBitLockerVolume(target.sourceRevision, target.partitionIndex);
      if (inspectEpochRef.current !== epoch) return false;
      setStatus(next);
      setCatalog(undefined);
      return true;
    } catch (reason) {
      if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
      return false;
    } finally {
      if (inspectEpochRef.current === epoch) setLoading(false);
    }
  }, [target]);

  const forget = useCallback(async () => {
    if (!target) {
      return false;
    }
    setLoading(true);
    setError(undefined);
    const epoch = inspectEpochRef.current;
    try {
      const next = await forgetPersistedBitLockerKey(target.sourceRevision, target.partitionIndex);
      if (inspectEpochRef.current !== epoch) return false;
      setStatus(next);
      return true;
    } catch (reason) {
      if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
      return false;
    } finally {
      if (inspectEpochRef.current === epoch) setLoading(false);
    }
  }, [target]);

  const startDictionaryAttack = useCallback(
    async (backend: BitLockerDictionaryBackend = 'cpu') => {
      if (
        !target ||
        dictionaryAttack?.phase === 'queued' ||
        dictionaryAttack?.phase === 'running' ||
        dictionaryAttack?.phase === 'cancelling'
      ) {
        return false;
      }
      setError(undefined);
      const epoch = inspectEpochRef.current;
      try {
        const selectedPath = singleDialogPath(
          await openDialog({
            multiple: false,
            directory: false,
            filters: [
              {
                name: 'BitLocker password dictionary',
                extensions: ['txt', 'dic', 'lst'],
              },
            ],
          }),
        );
        if (!selectedPath) {
          return false;
        }
        if (inspectEpochRef.current !== epoch) return false;
        const next = await startBitLockerDictionaryAttack(
          target.sourceRevision,
          target.partitionIndex,
          selectedPath,
          backend,
        );
        if (inspectEpochRef.current !== epoch) return false;
        setDictionaryAttack(next);
        if (next.phase === 'found') {
          await inspect();
        }
        return true;
      } catch (reason) {
        if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
        return false;
      }
    },
    [dictionaryAttack?.phase, inspect, target],
  );

  const cancelDictionaryAttack = useCallback(async () => {
    if (
      !target ||
      !dictionaryTaskId ||
      !dictionaryAttackPhase ||
      !['queued', 'running'].includes(dictionaryAttackPhase) ||
      dictionaryCancelling
    ) {
      return false;
    }
    setDictionaryCancelling(true);
    setError(undefined);
    const epoch = inspectEpochRef.current;
    try {
      const cancelled = await cancelBitLockerDictionaryAttack(target.sourceRevision, dictionaryTaskId);
      return cancelled;
    } catch (reason) {
      if (inspectEpochRef.current === epoch) setError(safeErrorMessage(reason));
      return false;
    } finally {
      if (inspectEpochRef.current === epoch) setDictionaryCancelling(false);
    }
  }, [dictionaryAttackPhase, dictionaryTaskId, dictionaryCancelling, target]);

  return {
    status,
    catalog,
    loading,
    unlocking,
    memoryUnlocking,
    importing,
    dictionaryAttack,
    dictionaryAttacking:
      dictionaryAttack?.phase === 'queued' ||
      dictionaryAttack?.phase === 'running' ||
      dictionaryAttack?.phase === 'cancelling',
    dictionaryCancelling,
    catalogImport,
    error,
    inspect,
    unlock,
    unlockFromMemoryImage,
    restore,
    importCatalog,
    lock,
    forget,
    startDictionaryAttack,
    cancelDictionaryAttack,
  };
}
