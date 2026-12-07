import { useQuery } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import { openFileHandle, readFileRange } from '@/lib/api/files';
import type { FileHexViewerState, ViewerHandle, ViewerRangeResponse } from '@/types/models';
import { getPreviewSettings } from '@/lib/settings';
import { parseOffsetInput } from '@/lib/hex-offset-parser';
import { errorMessage } from '@/lib/errors';
import { maxByteOffset, minByteOffset } from '@/lib/byte-offset';
import i18n from '@/i18n';
import type { EvidenceBinding } from '@/gen/proto/meow/evidence/v1/binding_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';
import {
  adoptPreviewHandle,
  ensurePreviewRequestActive,
  releasePreviewHandle,
  usePreviewHandleOwner,
} from '../previewHandleOwner';
import { PREVIEW_STALE_TIME } from './preview-constants';
import {
  clampRequestedRangeLength,
  getHexWindowSize,
  retainHexChunk,
  resolveWindowBaseOffset,
  retainedHexRanges,
  viewerRangeBelongsToSession,
  changedViewerSource,
} from './viewer-range';

export function useFileViewer(fileRef?: EvidenceRef, enabled = true, caseId?: string) {
  const preview = useMemo(() => getPreviewSettings(), []);
  const fileKey = `${caseId ?? ''}:${fileReferenceKey(fileRef)}`;
  const [sessionVersion, setSessionVersion] = useState(0);
  const owner = usePreviewHandleOwner(`${fileKey}:viewer:${sessionVersion}`);
  const session = useMemo(
    () => ({
      owner,
      key: crypto.randomUUID(),
      binding: undefined as EvidenceBinding | undefined,
      loading: false,
    }),
    [owner],
  );
  const [cache, setCache] = useState(() => ({
    session,
    chunks: {} as Record<string, ViewerRangeResponse>,
  }));
  const loadedChunks = useMemo(() => (cache.session === session ? cache.chunks : {}), [cache, session]);
  const loadedRanges = useMemo(() => retainedHexRanges(loadedChunks), [loadedChunks]);
  const [activeOffset, setActiveOffset] = useState(0n);
  const [jumpOffsetInput, setJumpOffsetInput] = useState('0x0');
  const [isLoadingMore, setIsLoadingMore] = useState(false);
  const [viewerError, setViewerError] = useState<string>();
  const [rangeError, setRangeError] = useState<unknown>();
  const activeSession = useRef(session);
  activeSession.current = session;

  useEffect(() => {
    setCache({ session, chunks: {} });
    setActiveOffset(0n);
    setJumpOffsetInput('0x0');
    setIsLoadingMore(false);
    setViewerError(undefined);
    setRangeError(undefined);
  }, [session]);

  const verifyRange = (handle: ViewerHandle, range: ViewerRangeResponse) => {
    if (!viewerRangeBelongsToSession(activeSession.current, session, handle, range)) {
      throw changedViewerSource();
    }
    return range;
  };

  const baseQuery = useQuery({
    queryKey: ['files', 'viewer', caseId ?? null, fileKey, session.key],
    enabled: Boolean(fileRef) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 0,
    queryFn: async ({ signal }) => {
      const handle = await openFileHandle(fileRef!, session.binding);
      await adoptPreviewHandle(session.owner, handle.handleId, signal);
      try {
        if (activeSession.current !== session) throw changedViewerSource();
        session.binding = handle.binding;
        const initialLength = getHexWindowSize(handle.size, preview.maxViewerRangeLength, preview.hexChunkBytes);
        const requestedLength = clampRequestedRangeLength(Math.max(1, initialLength));
        const range = await readFileRange({
          handleId: handle.handleId,
          offset: 0n,
          length: requestedLength,
        });
        await ensurePreviewRequestActive(session.owner, handle.handleId, signal);
        const verified = verifyRange(handle, range);
        setCache((current) =>
          activeSession.current === session
            ? {
                session,
                chunks: retainHexChunk(current.session === session ? current.chunks : {}, verified),
              }
            : current,
        );
        return handle;
      } catch (error) {
        await releasePreviewHandle(session.owner, handle.handleId);
        throw error;
      }
    },
  });

  const loadRange = async (offset: bigint) => {
    if (!baseQuery.data || session.loading || activeSession.current !== session) {
      return;
    }

    const handle = baseQuery.data;
    // Early return for empty files
    if (handle.size === 0n) {
      return;
    }

    const clampedOffset = minByteOffset(maxByteOffset(0n, offset), handle.size - 1n);
    const mode = handle.size <= BigInt(preview.maxViewerRangeLength) ? 'full' : 'chunked';
    const chunkSize = BigInt(preview.hexChunkBytes);
    const alignedOffset = mode === 'full' ? 0n : (clampedOffset / chunkSize) * chunkSize;
    if (loadedChunks[alignedOffset.toString()]) {
      setActiveOffset(clampedOffset);
      return;
    }

    session.loading = true;
    setIsLoadingMore(true);
    setViewerError(undefined);
    setRangeError(undefined);
    try {
      const length = clampRequestedRangeLength(
        Number(
          minByteOffset(
            BigInt(getHexWindowSize(handle.size, preview.maxViewerRangeLength, preview.hexChunkBytes)),
            handle.size - alignedOffset,
          ),
        ),
      );
      const range = verifyRange(
        handle,
        await readFileRange({
          handleId: handle.handleId,
          offset: alignedOffset,
          length,
        }),
      );
      if (activeSession.current !== session) {
        return;
      }
      setCache((current) => {
        if (activeSession.current !== session) return current;
        return {
          session,
          chunks: retainHexChunk(current.session === session ? current.chunks : {}, range),
        };
      });
      setActiveOffset(clampedOffset);
    } catch (error) {
      if (activeSession.current !== session) {
        return;
      }
      setRangeError(error);
      setViewerError(errorMessage(error, i18n.t('viewer.error.title')));
    } finally {
      if (activeSession.current === session) {
        session.loading = false;
        setIsLoadingMore(false);
      }
    }
  };

  const data = useMemo<FileHexViewerState | undefined>(() => {
    if (!baseQuery.data) {
      return undefined;
    }

    const handle = baseQuery.data;
    const mode = handle.size <= BigInt(preview.maxViewerRangeLength) ? 'full' : 'chunked';
    const baseOffset =
      mode === 'full' ? 0n : resolveWindowBaseOffset(activeOffset, preview.hexChunkBytes, loadedChunks);
    const activeChunk = loadedChunks[baseOffset.toString()];
    if (!activeChunk) return undefined;
    const rawBytes = activeChunk.data;
    const isFullyLoaded = loadedRanges.some((range) => range.start === 0n && range.end >= handle.size);
    const firstRange = loadedRanges[0];
    const lastRange = loadedRanges[loadedRanges.length - 1];

    return {
      handle,
      mode,
      chunkSize: preview.hexChunkBytes,
      fileSize: handle.size,
      rawBytes,
      baseOffset: activeChunk.offset,
      loadedRanges,
      activeOffset,
      jumpOffsetInput,
      isFullyLoaded,
      isLoadingMore,
      hasMoreBefore: Boolean(firstRange && firstRange.start > 0n),
      hasMoreAfter: Boolean(lastRange && lastRange.end < handle.size),
      error: viewerError,
    };
  }, [
    activeOffset,
    baseQuery.data,
    isLoadingMore,
    jumpOffsetInput,
    loadedChunks,
    loadedRanges,
    preview.hexChunkBytes,
    preview.maxViewerRangeLength,
    viewerError,
  ]);

  return {
    ...baseQuery,
    error: rangeError ?? baseQuery.error,
    isError: baseQuery.isError || rangeError !== undefined,
    refetch: () => setSessionVersion((current) => current + 1),
    data,
    clearRanges: () => setCache({ session, chunks: {} }),
    setJumpOffsetInput,
    loadRange,
    loadNextRange: () => {
      if (!data?.fileSize) {
        return Promise.resolve();
      }
      return loadRange(minByteOffset(data.fileSize - 1n, activeOffset + BigInt(preview.hexChunkBytes)));
    },
    loadPreviousRange: () => loadRange(maxByteOffset(0n, activeOffset - BigInt(preview.hexChunkBytes))),
    jumpToOffset: async (input?: string) => {
      const nextInput = input ?? jumpOffsetInput;
      const parsed = parseOffsetInput(nextInput);
      if (parsed === null || !data) {
        setViewerError(i18n.t('viewer.hex.invalidOffset'));
        return false;
      }
      if (data.fileSize === 0n) {
        return true;
      }
      const clamped = minByteOffset(parsed, data.fileSize - 1n);
      setJumpOffsetInput(nextInput);
      await loadRange(clamped);
      return true;
    },
  };
}
