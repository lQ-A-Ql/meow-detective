import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useCurrentCase, useDataSources } from '@/lib/query/case-session';
import { useImportEventState } from '@/features/jobs/import-event-state';
import { useJobsSnapshot } from '@/features/jobs/hooks';
import { buildBottomDrawerModel } from '@/features/jobs/model/bottom-drawer-model';
import { useUiStore } from '@/stores/ui-store';

export function useBottomDrawerModel() {
  const { t } = useTranslation();
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const jobsQuery = useJobsSnapshot(caseId);
  const dataSourcesQuery = useDataSources();
  const importSignals = useImportEventState(caseId);
  const drawerOpen = useUiStore((state) => state.drawerOpen);
  const toggleDrawer = useUiStore((state) => state.toggleDrawer);
  const warnings = useMemo(
    () => jobsQuery.data?.flatMap((job) => (job.warning ? [job.warning] : [])),
    [jobsQuery.data],
  );
  const trace = useMemo(() => jobsQuery.data?.flatMap((job) => (job.trace ? [job.trace] : [])), [jobsQuery.data]);

  return buildBottomDrawerModel({
    drawerOpen,
    toggleDrawer,
    jobs: jobsQuery.data,
    jobsError: jobsQuery.error,
    warnings,
    warningsError: jobsQuery.error,
    dataSources: dataSourcesQuery.data,
    dataSourcesError: dataSourcesQuery.error,
    trace,
    traceError: jobsQuery.error,
    importSignals,
    t,
  });
}
