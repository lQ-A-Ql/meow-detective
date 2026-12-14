import type { ReactNode } from 'react';
import { BottomDrawer } from '@/features/jobs/components/BottomDrawer';
import { useBottomDrawerModel } from '@/features/jobs/use-bottom-drawer-model';

export function BottomDrawerContainer({ analysisProgress }: { analysisProgress?: ReactNode }) {
  const model = useBottomDrawerModel();
  return <BottomDrawer model={model} analysisProgress={analysisProgress} />;
}
