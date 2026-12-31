import { useState } from 'react';
import type { StorageObject } from '@/types/infrastructure';

const pageSize = 16;

export function useProtectionGroups(item: StorageObject | undefined) {
  const groups = item?.protection ?? [];
  const version = item?.versionId;
  const [cursor, setCursor] = useState({ version, start: 0 });
  if (cursor.version !== version) setCursor({ version, start: 0 });
  const start = cursor.version === version ? cursor.start : 0;
  return {
    page: groups.slice(start, start + pageSize),
    previous: start > 0 ? () => setCursor({ version, start: start - pageSize }) : undefined,
    next: start + pageSize < groups.length ? () => setCursor({ version, start: start + pageSize }) : undefined,
  };
}

export type ProtectionGroupsModel = ReturnType<typeof useProtectionGroups>;
