import type { ReactNode } from 'react';
import { BottomDrawerController } from '@/features/jobs/containers/BottomDrawerController';
import { useBottomDrawerModel } from '@/features/jobs/use-bottom-drawer-model';
import { StructureRunStatusContainer } from '@/features/structure-runs';

export function BottomDrawerContainer({ analysisProgress }: { analysisProgress?: ReactNode }) {
  const model = useBottomDrawerModel();
  return (
    <BottomDrawerController
      model={model}
      analysisProgress={analysisProgress}
      renderStructureRun={(runId) => <StructureRunStatusContainer runId={runId} />}
    />
  );
}
