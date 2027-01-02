import type { useNetworkTopologyCanvasModel } from '../use-network-topology-canvas-model';
import { CanvasSurface } from '@/app/components/ui/canvas-surface';
import { cn } from '@/app/components/ui/utils';

export function NetworkTopologyCanvasView({ model }: { model: ReturnType<typeof useNetworkTopologyCanvasModel> }) {
  const {
    t,
    containerRef,
    canvasRef,
    dragging,
    handlePointerDown,
    handlePointerMove,
    handlePointerUp,
    handlePointerCancel,
    handleKeyDown,
  } = model;

  return (
    <div ref={containerRef} className="relative h-full w-full overflow-hidden select-none">
      <CanvasSurface
        ref={canvasRef}
        containerClassName="h-full w-full overflow-hidden"
        className={cn('block h-full w-full touch-none', dragging ? 'cursor-grabbing' : 'cursor-grab')}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerCancel}
        onKeyDown={handleKeyDown}
        tabIndex={0}
        role="img"
        aria-label={t('infrastructure.networkTopology.canvasLabel')}
      />
    </div>
  );
}
