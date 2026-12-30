import { useState } from 'react';
import type { ProtectionGroup } from '@/gen/proto/meow/infrastructure/v1/graph_pb';

const pageSize = 16;

export function useProtectionGroups(groups: ProtectionGroup[]) {
  const [start, setStart] = useState(0);
  return {
    page: groups.slice(start, start + pageSize),
    previous: start > 0 ? () => setStart(start - pageSize) : undefined,
    next: start + pageSize < groups.length ? () => setStart(start + pageSize) : undefined,
  };
}
