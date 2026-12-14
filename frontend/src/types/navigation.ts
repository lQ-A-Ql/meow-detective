export type PageKey =
  | 'home'
  | 'files'
  | 'emulation'
  | 'analysis'
  | 'infrastructure'
  | 'v3'
  | 'search'
  | 'timeline'
  | 'artifacts'
  | 'reports'
  | 'logs';

export interface NavigationLink {
  to: string;
  page: PageKey;
}

export interface NavigationModel {
  links: NavigationLink[];
  runningCount: number;
  toggleDrawer: () => void;
  openSettings: () => void;
}
