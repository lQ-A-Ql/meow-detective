import { Outlet } from 'react-router';
import { ShellContainer } from '@/features/shell';

export function Layout() {
  return (
    <ShellContainer>
      <Outlet />
    </ShellContainer>
  );
}
