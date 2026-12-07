import { useCallback, useEffect, useRef } from 'react';
import { cancelHexSearch, getHexSearchStatus, startHexSearch } from '@/lib/api/files';
import { isApiErrorDto } from '@/lib/errors';
import { useHexSearchStore } from '@/stores/hex-search-store';
import type { HexSearchMode, HexSearchPhase } from '@/types/models';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

const POLL_INTERVAL_MS = 500;

const NON_TERMINAL_PHASES = new Set<HexSearchPhase>(['queued', 'running', 'cancelling']);

export function isHexSearchActive(phase: HexSearchPhase | undefined) {
  return phase !== undefined && NON_TERMINAL_PHASES.has(phase);
}

export function hexSearchErrorKey(error: string | undefined) {
  switch (error?.toLowerCase()) {
    case 'source_unavailable':
      return 'preview.hex.search.errorSourceUnavailable';
    case 'unsupported_source':
      return 'preview.hex.search.errorUnsupportedSource';
    case 'io_error':
      return 'preview.hex.search.errorIo';
    case 'hex_search_busy':
    case 'conflict':
      return 'preview.hex.search.busy';
    case 'invalid_pattern':
      return 'preview.hex.search.invalidPattern';
    default:
      return 'preview.hex.search.errorFallback';
  }
}

export function hexPatternByteLength(mode: HexSearchMode, pattern: string): number | undefined {
  if (mode === 'hex') {
    const normalized = pattern.replace(/0x/gi, '').replace(/[\s,]/g, '');
    if (!normalized || normalized.length % 2 !== 0 || !/^[0-9a-f]+$/i.test(normalized)) return undefined;
    const bytes = normalized.length / 2;
    return bytes >= 1 && bytes <= 64 ? bytes : undefined;
  }
  const bytes = new TextEncoder().encode(pattern).length;
  return bytes >= 1 && bytes <= 256 ? bytes : undefined;
}

export interface UseHexSearchOptions {
  fileId?: string;
  fileRef?: EvidenceRef;
  onJump: (offset: string) => Promise<boolean> | boolean | void;
}

export function useHexSearch({ fileId, fileRef, onJump }: UseHexSearchOptions) {
  const referenceKey = fileReferenceKey(fileRef);
  const key = `${fileId ?? ''}:${referenceKey}`;
  const state = useHexSearchStore((store) => (fileRef ? store.byFile[key] : undefined));
  const beginSearch = useHexSearchStore((store) => store.beginSearch);
  const applyStatus = useHexSearchStore((store) => store.applyStatus);
  const failSearch = useHexSearchStore((store) => store.failSearch);
  const markCancelling = useHexSearchStore((store) => store.markCancelling);
  const setActiveIndex = useHexSearchStore((store) => store.setActiveIndex);
  const resetStore = useHexSearchStore((store) => store.reset);
  const onJumpRef = useRef(onJump);
  const lastJumpRef = useRef<string>();
  const active = isHexSearchActive(state?.phase);
  const sequence = state?.sequence;
  const taskId = state?.taskId;

  useEffect(() => {
    onJumpRef.current = onJump;
  }, [onJump]);

  useEffect(() => {
    if (!fileId || !fileRef || !active || sequence === undefined || !taskId) return;
    let disposed = false;
    let inFlight = false;
    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const status = await getHexSearchStatus({ fileRef });
        if (!disposed && status && status.taskId === taskId) applyStatus(key, sequence, status);
      } catch (error) {
        if (!disposed) failSearch(key, sequence, isApiErrorDto(error) ? error.code : 'hex_search_failed');
      } finally {
        inFlight = false;
      }
    };
    const timer = window.setInterval(() => void poll(), POLL_INTERVAL_MS);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [active, applyStatus, failSearch, fileId, fileRef, key, sequence, taskId]);

  useEffect(() => {
    if (!fileId || !state || state.activeIndex < 0) return;
    const start = state.matches[state.activeIndex];
    if (start === undefined) return;
    const jumpKey = `${state.sequence}:${state.taskId}:${state.activeIndex}`;
    if (lastJumpRef.current === jumpKey) return;
    lastJumpRef.current = jumpKey;
    void onJumpRef.current(`0x${start.toString(16)}`);
  }, [fileId, state]);

  const start = useCallback(
    async (mode: HexSearchMode, pattern: string) => {
      if (!fileId || !fileRef) return;
      const requestSequence = beginSearch(key, mode, pattern);
      try {
        const status = await startHexSearch({ fileRef, mode, pattern });
        applyStatus(key, requestSequence, status);
      } catch (error) {
        failSearch(key, requestSequence, isApiErrorDto(error) ? error.code : 'hex_search_failed');
      }
    },
    [applyStatus, beginSearch, failSearch, fileId, fileRef, key],
  );

  const cancel = useCallback(async () => {
    if (!fileId || !fileRef || !active || sequence === undefined) return;
    markCancelling(key, sequence);
    try {
      await cancelHexSearch({ fileRef });
    } catch (error) {
      failSearch(key, sequence, isApiErrorDto(error) ? error.code : 'hex_search_failed');
    }
  }, [active, failSearch, fileId, fileRef, key, markCancelling, sequence]);

  const reset = useCallback(async () => {
    if (!fileId || !fileRef || sequence === undefined) return;
    if (active) {
      try {
        await cancelHexSearch({ fileRef });
      } catch (error) {
        failSearch(key, sequence, isApiErrorDto(error) ? error.code : 'hex_search_failed');
        return;
      }
    }
    resetStore(key, sequence);
  }, [active, failSearch, fileId, fileRef, key, resetStore, sequence]);

  const next = useCallback(() => {
    if (!fileId || !state || state.matches.length === 0) return;
    setActiveIndex(key, state.activeIndex + 1);
  }, [fileId, key, setActiveIndex, state]);

  const previous = useCallback(() => {
    if (!fileId || !state || state.matches.length === 0) return;
    setActiveIndex(key, state.activeIndex - 1);
  }, [fileId, key, setActiveIndex, state]);

  return { state, start, cancel, reset, next, previous };
}
