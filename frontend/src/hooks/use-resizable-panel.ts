import { useResizableDimension } from './use-resizable-dimension';

interface UseResizablePanelOptions {
  defaultWidth: number;
  minWidth?: number;
  maxWidth?: number;
  storageKey?: string;
}

export function useResizablePanel({
  defaultWidth,
  minWidth = 160,
  maxWidth = 400,
  storageKey,
}: UseResizablePanelOptions) {
  const { size, isResizing, onResizeStart } = useResizableDimension({
    defaultSize: defaultWidth,
    minSize: minWidth,
    maxSize: maxWidth,
    storageKey,
    axis: 'x',
  });
  return { width: size, isResizing, onResizeStart };
}
