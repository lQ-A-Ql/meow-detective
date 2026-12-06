import { useMemo, useRef, useState, useCallback, useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { BYTES_PER_ROW, formatByteWindowLine, formatOffset } from '@/components/viewers/hex-viewer-model';
import type { HexLoadedRange } from '@/types/models';
import { minByteOffset, maxByteOffset } from '@/lib/byte-offset';

interface HexViewerProps {
  rawBytes: Uint8Array;
  baseOffset?: bigint;
  fileSize?: bigint;
  lineHeight?: number;
  activeOffset?: bigint;
  highlightRange?: { start: bigint; end: bigint };
  loadedRanges?: HexLoadedRange[];
  onNeedMoreRange?: (direction: 'previous' | 'next') => void;
  searchRanges?: Array<{ start: bigint; end: bigint }>;
  activeMatchStart?: bigint;
}

const DEFAULT_CONTAINER_HEIGHT = 600;

const OVERSCAN_ROWS = 5;

interface VisibleRange {
  startIndex: number;
  endIndex: number;
}

interface ByteSelection {
  anchor: bigint;
  focus: bigint;
}

function byteOffsetFromTarget(target: EventTarget | null): bigint | undefined {
  if (!(target instanceof Element)) return undefined;
  const cell = target.closest<HTMLElement>('[data-byte-offset]');
  if (!cell) return undefined;
  const offset = cell.dataset.byteOffset;
  return offset && /^[0-9]+$/.test(offset) ? BigInt(offset) : undefined;
}

function byteOffsetFromPointer(event: React.PointerEvent<HTMLDivElement>): bigint | undefined {
  const directOffset = byteOffsetFromTarget(event.target);
  if (directOffset !== undefined) return directOffset;
  if (typeof document.elementFromPoint !== 'function') return undefined;
  return byteOffsetFromTarget(document.elementFromPoint(event.clientX, event.clientY));
}

function visibleRangeFor(
  scrollTop: number,
  containerHeight: number,
  lineHeight: number,
  rowCount: number,
): VisibleRange {
  return {
    startIndex: Math.max(0, Math.floor(scrollTop / lineHeight) - OVERSCAN_ROWS),
    endIndex: Math.min(rowCount, Math.ceil((scrollTop + containerHeight) / lineHeight) + OVERSCAN_ROWS),
  };
}
export function useHexViewerModel({
  rawBytes,
  baseOffset = 0n,
  fileSize,
  lineHeight = 24,
  activeOffset,
  highlightRange,
  loadedRanges,
  onNeedMoreRange,
  searchRanges,
  activeMatchStart,
}: HexViewerProps) {
  const { t } = useTranslation();

  const containerRef = useRef<HTMLDivElement>(null);

  const dragAnchorRef = useRef<bigint>();

  const draggingRef = useRef(false);

  const [containerHeight, setContainerHeight] = useState(DEFAULT_CONTAINER_HEIGHT);

  const [hoveredOffset, setHoveredOffset] = useState<bigint>();

  const [selection, setSelection] = useState<ByteSelection>();

  const byteWindow = useMemo(() => ({ rawBytes, baseOffset, fileSize }), [baseOffset, fileSize, rawBytes]);

  const rowCount = Math.ceil(rawBytes.length / BYTES_PER_ROW);

  const selectableRange = useMemo(() => {
    if (byteWindow.rawBytes.length) {
      return {
        start: byteWindow.baseOffset,
        end: byteWindow.baseOffset + BigInt(byteWindow.rawBytes.length) - 1n,
      };
    }
    return undefined;
  }, [byteWindow.baseOffset, byteWindow.rawBytes]);

  const [visibleRange, setVisibleRange] = useState<VisibleRange>(() =>
    visibleRangeFor(0, DEFAULT_CONTAINER_HEIGHT, lineHeight, rowCount),
  );

  const updateVisibleRange = useCallback(
    (scrollTop: number, viewportHeight: number) => {
      const nextRange = visibleRangeFor(scrollTop, viewportHeight, lineHeight, rowCount);
      setVisibleRange((currentRange) =>
        currentRange.startIndex === nextRange.startIndex && currentRange.endIndex === nextRange.endIndex
          ? currentRange
          : nextRange,
      );
    },
    [lineHeight, rowCount],
  );

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const updateContainerHeight = () => {
      const nextHeight = container.clientHeight;
      if (nextHeight > 0) {
        setContainerHeight((currentHeight) => (currentHeight === nextHeight ? currentHeight : nextHeight));
        updateVisibleRange(container.scrollTop, nextHeight);
      }
    };

    updateContainerHeight();

    if (typeof ResizeObserver === 'undefined') return;

    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const nextHeight = entry.contentRect.height;
        if (nextHeight > 0) {
          setContainerHeight((currentHeight) => (currentHeight === nextHeight ? currentHeight : nextHeight));
          updateVisibleRange(container.scrollTop, nextHeight);
        }
      }
    });

    observer.observe(container);
    return () => observer.disconnect();
  }, [updateVisibleRange]);

  useEffect(() => {
    const container = containerRef.current;
    updateVisibleRange(container?.scrollTop ?? 0, container?.clientHeight || containerHeight);
  }, [containerHeight, rowCount, updateVisibleRange]);

  const visibleLines = useMemo(() => {
    return Array.from({ length: visibleRange.endIndex - visibleRange.startIndex }, (_, index) => {
      const lineIndex = visibleRange.startIndex + index;
      return {
        parsed: formatByteWindowLine(byteWindow.rawBytes, lineIndex, byteWindow.baseOffset),
        lineIndex,
      };
    });
  }, [byteWindow, visibleRange.endIndex, visibleRange.startIndex]);

  const handleScroll = useCallback(
    (e: React.UIEvent<HTMLDivElement>) => {
      const nextScrollTop = e.currentTarget.scrollTop;
      updateVisibleRange(nextScrollTop, e.currentTarget.clientHeight);

      if (!onNeedMoreRange) {
        return;
      }

      const maxScrollTop = Math.max(0, e.currentTarget.scrollHeight - e.currentTarget.clientHeight);
      if (nextScrollTop <= lineHeight * OVERSCAN_ROWS) {
        // A first chunk starts at zero. Do not duplicate the initial IPC range
        // read when a new viewport reports its initial scroll position.
        if (byteWindow.baseOffset > 0n) {
          onNeedMoreRange('previous');
        }
      } else if (maxScrollTop - nextScrollTop <= lineHeight * (OVERSCAN_ROWS + 2)) {
        const hasMoreAfter =
          byteWindow.fileSize === undefined ||
          byteWindow.baseOffset + BigInt(byteWindow.rawBytes.length) < byteWindow.fileSize;
        if (hasMoreAfter) {
          onNeedMoreRange('next');
        }
      }
    },
    [byteWindow, lineHeight, onNeedMoreRange, updateVisibleRange],
  );

  const handlePointerMove = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    const offset = byteOffsetFromPointer(event);
    if (offset === undefined) return;
    if (draggingRef.current && dragAnchorRef.current !== undefined) {
      event.preventDefault();
      setSelection({ anchor: dragAnchorRef.current, focus: offset });
      return;
    }
    setHoveredOffset((current) => (current === offset ? current : offset));
  }, []);

  const handlePointerDown = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => {
      if (event.button > 0) return;
      const offset = byteOffsetFromTarget(event.target);
      if (offset === undefined) return;
      event.preventDefault();
      event.currentTarget.focus();
      const anchor = event.shiftKey && selection ? selection.anchor : offset;
      dragAnchorRef.current = anchor;
      draggingRef.current = true;
      setHoveredOffset(undefined);
      setSelection({ anchor, focus: offset });
    },
    [selection],
  );

  const finishPointerSelection = useCallback(() => {
    draggingRef.current = false;
    dragAnchorRef.current = undefined;
  }, []);

  useEffect(() => {
    window.addEventListener('pointerup', finishPointerSelection);
    window.addEventListener('pointercancel', finishPointerSelection);
    window.addEventListener('blur', finishPointerSelection);
    return () => {
      window.removeEventListener('pointerup', finishPointerSelection);
      window.removeEventListener('pointercancel', finishPointerSelection);
      window.removeEventListener('blur', finishPointerSelection);
    };
  }, [finishPointerSelection]);

  const handleKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      if (!selectableRange) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        setSelection(undefined);
        return;
      }
      const current =
        selection?.focus ??
        (activeOffset !== undefined && activeOffset >= selectableRange.start && activeOffset <= selectableRange.end
          ? activeOffset
          : selectableRange.start);
      let next = current;
      switch (event.key) {
        case 'ArrowLeft':
          next -= 1n;
          break;
        case 'ArrowRight':
          next += 1n;
          break;
        case 'ArrowUp':
          next -= BigInt(BYTES_PER_ROW);
          break;
        case 'ArrowDown':
          next += BigInt(BYTES_PER_ROW);
          break;
        case 'Home':
          next = current - ((current - selectableRange.start) % BigInt(BYTES_PER_ROW));
          break;
        case 'End':
          next = current + (BigInt(BYTES_PER_ROW) - 1n - ((current - selectableRange.start) % BigInt(BYTES_PER_ROW)));
          break;
        default:
          return;
      }
      event.preventDefault();
      next = minByteOffset(selectableRange.end, maxByteOffset(selectableRange.start, next));
      setHoveredOffset(undefined);
      setSelection({
        anchor: event.shiftKey ? (selection?.anchor ?? current) : next,
        focus: next,
      });

      const container = containerRef.current;
      if (!container) return;
      const rowIndex = Number((next - selectableRange.start) / BigInt(BYTES_PER_ROW));
      const rowTop = rowIndex * lineHeight;
      const rowBottom = rowTop + lineHeight;
      let nextScrollTop = container.scrollTop;
      if (rowTop < container.scrollTop) {
        nextScrollTop = rowTop;
      } else if (rowBottom > container.scrollTop + container.clientHeight) {
        nextScrollTop = rowBottom - container.clientHeight;
      }
      if (nextScrollTop !== container.scrollTop) {
        container.scrollTop = nextScrollTop;
        updateVisibleRange(nextScrollTop, container.clientHeight || containerHeight);
      }
    },
    [activeOffset, containerHeight, lineHeight, selectableRange, selection, updateVisibleRange],
  );

  useEffect(() => {
    setSelection(undefined);
  }, [highlightRange?.start, highlightRange?.end]);

  useEffect(() => {
    draggingRef.current = false;
    dragAnchorRef.current = undefined;
    setHoveredOffset(undefined);
    setSelection(undefined);
  }, [byteWindow.baseOffset, rawBytes]);

  useEffect(() => {
    if (activeOffset === undefined || !containerRef.current) {
      return;
    }
    const firstVisibleOffset = byteWindow.baseOffset;
    const lineIndex = Math.min(
      Math.max(0, rowCount - 1),
      Number(
        minByteOffset(
          BigInt(Math.max(0, rowCount - 1)),
          maxByteOffset(0n, (activeOffset - firstVisibleOffset) / BigInt(BYTES_PER_ROW)),
        ),
      ),
    );
    const nextScrollTop = lineIndex * lineHeight;
    containerRef.current.scrollTop = nextScrollTop;
    updateVisibleRange(nextScrollTop, containerRef.current.clientHeight || containerHeight);
  }, [activeOffset, byteWindow, containerHeight, lineHeight, rowCount, updateVisibleRange]);

  const offsetWidth = useMemo(() => {
    if (rowCount === 0) return 80;
    const lastOffset = formatOffset(
      maxByteOffset(
        byteWindow.baseOffset + BigInt(Math.max(0, byteWindow.rawBytes.length - 1)),
        byteWindow.fileSize ? byteWindow.fileSize - 1n : 0n,
      ),
    );
    return Math.max(80, lastOffset.length * 10 + 16);
  }, [byteWindow, rowCount]);

  const selectionStart = selection ? minByteOffset(selection.anchor, selection.focus) : highlightRange?.start;

  const selectionEnd = selection ? maxByteOffset(selection.anchor, selection.focus) : highlightRange?.end;
  const handlePointerLeave = () => {
    if (!draggingRef.current) setHoveredOffset(undefined);
  };
  return {
    handlePointerLeave,
    lineHeight,
    loadedRanges,
    t,
    containerRef,
    draggingRef,
    hoveredOffset,
    setHoveredOffset,
    selection,
    rowCount,
    visibleRange,
    visibleLines,
    handleScroll,
    handlePointerMove,
    handlePointerDown,
    finishPointerSelection,
    handleKeyDown,
    offsetWidth,
    selectionStart,
    selectionEnd,
    searchRanges,
    activeMatchStart,
  };
}
