import { create } from 'zustand';
import type { HexSearchMode, HexSearchPhase, HexSearchStatus } from '@/types/models';

export interface HexSearchFileState {
  sequence: number;
  mode: HexSearchMode;
  pattern: string;
  taskId?: string;
  phase?: HexSearchPhase;
  scannedBytes: bigint;
  totalBytes: bigint;
  matches: bigint[];
  truncated: boolean;
  activeIndex: number;
  error?: string;
}

interface HexSearchStore {
  byFile: Record<string, HexSearchFileState>;
  nextSequence: number;
  beginSearch: (fileId: string, mode: HexSearchMode, pattern: string) => number;
  applyStatus: (fileId: string, sequence: number, status: HexSearchStatus) => void;
  failSearch: (fileId: string, sequence: number, error: string) => void;
  markCancelling: (fileId: string, sequence: number) => void;
  setActiveIndex: (fileId: string, index: number) => void;
  reset: (fileId: string, sequence: number) => void;
}

const emptyState = (sequence: number, mode: HexSearchMode, pattern: string): HexSearchFileState => ({
  sequence,
  mode,
  pattern,
  phase: 'queued',
  scannedBytes: 0n,
  totalBytes: 0n,
  matches: [],
  truncated: false,
  activeIndex: -1,
});

export const useHexSearchStore = create<HexSearchStore>((set, get) => ({
  byFile: {},
  nextSequence: 0,
  beginSearch(fileId, mode, pattern) {
    const sequence = get().nextSequence;
    set((state) => ({
      nextSequence: sequence + 1,
      byFile: { ...state.byFile, [fileId]: emptyState(sequence, mode, pattern) },
    }));
    return sequence;
  },
  applyStatus(fileId, sequence, status) {
    set((state) => {
      const previous = state.byFile[fileId];
      if (!previous || previous.sequence !== sequence || (previous.taskId && previous.taskId !== status.taskId)) {
        return state;
      }
      const sameTask = previous.taskId === status.taskId;
      const matches = sameTask && previous.matches.length === status.matches.length ? previous.matches : status.matches;
      const activeIndex =
        matches.length === 0
          ? -1
          : sameTask && previous.activeIndex >= 0
            ? Math.min(previous.activeIndex, matches.length - 1)
            : 0;
      const next: HexSearchFileState = {
        sequence,
        mode: previous.mode,
        pattern: previous.pattern,
        taskId: status.taskId,
        phase:
          previous.phase === 'cancelling' && ['queued', 'running'].includes(status.phase) ? 'cancelling' : status.phase,
        scannedBytes: status.scannedBytes,
        totalBytes: status.totalBytes,
        matches,
        truncated: status.truncated,
        activeIndex,
        error: status.error,
      };
      return { byFile: { ...state.byFile, [fileId]: next } };
    });
  },
  failSearch(fileId, sequence, error) {
    set((state) => {
      const previous = state.byFile[fileId];
      if (!previous || previous.sequence !== sequence) return state;
      return { byFile: { ...state.byFile, [fileId]: { ...previous, phase: 'failed', error } } };
    });
  },
  markCancelling(fileId, sequence) {
    set((state) => {
      const previous = state.byFile[fileId];
      if (!previous || previous.sequence !== sequence) return state;
      return { byFile: { ...state.byFile, [fileId]: { ...previous, phase: 'cancelling' } } };
    });
  },
  setActiveIndex(fileId, index) {
    set((state) => {
      const previous = state.byFile[fileId];
      if (!previous || previous.matches.length === 0) return state;
      const activeIndex = ((index % previous.matches.length) + previous.matches.length) % previous.matches.length;
      return { byFile: { ...state.byFile, [fileId]: { ...previous, activeIndex } } };
    });
  },
  reset(fileId, sequence) {
    set((state) => {
      if (state.byFile[fileId]?.sequence !== sequence) return state;
      const byFile = { ...state.byFile };
      delete byFile[fileId];
      return { byFile };
    });
  },
}));
