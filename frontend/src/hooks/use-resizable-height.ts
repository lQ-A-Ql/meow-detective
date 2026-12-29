import { useResizableDimension } from './use-resizable-dimension';

interface UseResizableHeightOptions {
  defaultHeight: number;
  minHeight?: number;
  maxHeight?: number;
  storageKey?: string;
}

export function useResizableHeight({
  defaultHeight,
  minHeight = 120,
  maxHeight = 600,
  storageKey,
}: UseResizableHeightOptions) {
  const { size, isResizing, onResizeStart } = useResizableDimension({
    defaultSize: defaultHeight,
    minSize: minHeight,
    maxSize: maxHeight,
    storageKey,
    axis: 'y',
    invert: true,
  });
  return { height: size, isResizing, onResizeStart };
}
