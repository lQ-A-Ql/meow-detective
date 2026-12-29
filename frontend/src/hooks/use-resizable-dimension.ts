import { useCallback, useEffect, useRef, useState } from 'react';

interface UseResizableDimensionOptions {
  defaultSize: number;
  minSize: number;
  maxSize: number;
  storageKey?: string;
  axis: 'x' | 'y';
  /** Invert pointer delta (e.g. top-edge drawer handle grows upward). */
  invert?: boolean;
}

export function useResizableDimension({
  defaultSize,
  minSize,
  maxSize,
  storageKey,
  axis,
  invert = false,
}: UseResizableDimensionOptions) {
  const [size, setSize] = useState(() => {
    if (storageKey) {
      try {
        const saved = localStorage.getItem(storageKey);
        if (saved) {
          const parsed = parseInt(saved, 10);
          if (!isNaN(parsed)) {
            return Math.max(minSize, Math.min(maxSize, parsed));
          }
        }
      } catch {
        // Storage can be unavailable (disabled or private mode); fall back to the default.
      }
    }
    return defaultSize;
  });

  const [isResizing, setIsResizing] = useState(false);
  const dragCleanupRef = useRef<(() => void) | undefined>(undefined);

  useEffect(
    () => () => {
      dragCleanupRef.current?.();
    },
    [],
  );

  useEffect(() => {
    if (!storageKey) {
      return;
    }
    try {
      localStorage.setItem(storageKey, size.toString());
    } catch {
      // Persistence is best-effort; a blocked write must not break dragging.
    }
  }, [size, storageKey]);

  const onResizeStart = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      setIsResizing(true);

      const startPos = axis === 'x' ? e.clientX : e.clientY;
      const startSize = size;

      const handleMouseMove = (moveEvent: MouseEvent) => {
        const currentPos = axis === 'x' ? moveEvent.clientX : moveEvent.clientY;
        const diff = invert ? startPos - currentPos : currentPos - startPos;
        setSize(Math.max(minSize, Math.min(maxSize, startSize + diff)));
      };

      const stopListening = () => {
        document.removeEventListener('mousemove', handleMouseMove);
        document.removeEventListener('mouseup', handleMouseUp);
        dragCleanupRef.current = undefined;
      };

      const handleMouseUp = () => {
        setIsResizing(false);
        stopListening();
      };

      document.addEventListener('mousemove', handleMouseMove);
      document.addEventListener('mouseup', handleMouseUp);
      dragCleanupRef.current = stopListening;
    },
    [size, minSize, maxSize, axis, invert],
  );

  return { size, isResizing, onResizeStart };
}
