import { Archive, Database, Folder, HardDrive, Monitor, Server } from '@/components/icons';

/** Icon component for a data source kind, sized for inline badges. */
export function sourceKindIcon(kind: string) {
  switch (kind) {
    case 'e01':
      return HardDrive;
    case 'raw':
      return Server;
    case 'local_disk':
      return HardDrive;
    case 'logical_directory':
      return Folder;
    case 'logical_archive':
      return Archive;
    case 'android_sparse':
      return HardDrive;
    default:
      return Monitor;
  }
}

/** Larger icon for forms/selection UI (not inline badges). */
export function sourceKindIconLarge(kind: string) {
  switch (kind) {
    case 'e01':
      return Database;
    case 'raw':
      return Server;
    case 'local_disk':
      return HardDrive;
    case 'logical_directory':
      return Folder;
    case 'logical_archive':
      return Archive;
    case 'android_sparse':
      return Database;
    default:
      return Monitor;
  }
}
