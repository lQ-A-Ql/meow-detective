import type { PropsWithChildren } from 'react';
import { AppShell } from '@/components/layout/AppShell';
import { AnalysisProgressDrawerContainer } from '@/features/analysis/containers/AnalysisProgressDrawerContainer';
import { BottomDrawerContainer } from '@/features/jobs/containers/BottomDrawerContainer';
import { useShellModel } from '../use-shell-model';
import { ActivityBarContainer } from './ActivityBarContainer';
import { useUpdateStartup } from '@/features/app-update/use-update-model';

export function ShellContainer({ children }: PropsWithChildren) {
  useUpdateStartup();
  const model = useShellModel();
  return (
    <AppShell
      {...model}
      activityBar={<ActivityBarContainer />}
      bottomDrawer={<BottomDrawerContainer analysisProgress={<AnalysisProgressDrawerContainer />} />}
    >
      {children}
    </AppShell>
  );
}
