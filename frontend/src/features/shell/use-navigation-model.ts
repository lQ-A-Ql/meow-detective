import { useNavigate } from 'react-router';
import { useCurrentCase } from '@/lib/query/case-session';
import { useJobsSnapshot } from '@/features/jobs/hooks';
import { useUiStore } from '@/stores/ui-store';
import type { NavigationLink, NavigationModel } from '@/types/navigation';

export type { NavigationLink, NavigationModel };

const productionLinks: NavigationLink[] = [
  { to: '/', page: 'home' },
  { to: '/files', page: 'files' },
  { to: '/emulation', page: 'emulation' },
  { to: '/analysis', page: 'analysis' },
  { to: '/infrastructure/linux', page: 'infrastructure' },
  { to: '/v3', page: 'v3' },
  { to: '/search', page: 'search' },
  { to: '/timeline', page: 'timeline' },
  { to: '/artifacts', page: 'artifacts' },
  { to: '/reports', page: 'reports' },
  { to: '/logs', page: 'logs' },
];

/** Navigation destinations and job status for the activity rail. */
export function useNavigationModel(): NavigationModel {
  const navigate = useNavigate();
  const currentCase = useCurrentCase();
  const { data: jobs } = useJobsSnapshot(currentCase.data?.id);
  const toggleDrawer = useUiStore((state) => state.toggleDrawer);

  return {
    links: productionLinks,
    runningCount: jobs?.filter((job) => job.status === 'running').length ?? 0,
    toggleDrawer,
    openSettings() {
      navigate('/settings');
    },
  };
}
