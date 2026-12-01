import { Archive, Monitor, Server, Folder, Database, HardDrive } from '@/components/icons';
import i18n from '@/i18n';
import type { DataSourceSummary } from '@/types/models';

export type DataSourcePlatform = DataSourceSummary['platform'];

/** User-facing label for a data source kind. */
export function sourceKindLabel(kind: string): string {
  switch (kind) {
    case 'e01':
      return 'E01';
    case 'raw':
      return 'RAW';
    case 'local_disk':
      return i18n.t('common.dataSourceKinds.localDisk');
    case 'logical_directory':
      return i18n.t('common.dataSourceKinds.directory');
    case 'logical_archive':
      return i18n.t('common.dataSourceKinds.archive');
    case 'android_sparse':
      return 'Android Sparse';
    case 'ceph_rbd':
      return i18n.t('common.dataSourceKinds.cephRbd');
    case 'ceph_fs':
      return i18n.t('common.dataSourceKinds.cephFs');
    case 'md_raid':
      return i18n.t('common.dataSourceKinds.mdRaid');
    case 'lvm_logical_volume':
      return i18n.t('common.dataSourceKinds.lvmLogicalVolume');
    case 'btrfs_pool':
      return i18n.t('common.dataSourceKinds.btrfsPool');
    case 'nested_range':
      return i18n.t('common.dataSourceKinds.nestedRange');
    default:
      return kind;
  }
}

export function dataSourceParentLabel(dataSource: Pick<DataSourceSummary, 'derivation'>): string | undefined {
  const parents = dataSource.derivation?.parents.map((parent) => parent.name).filter(Boolean) ?? [];
  return parents.length ? parents.join(' + ') : undefined;
}

export function dataSourceQualifiedName(dataSource: DataSourceSummary): string {
  const parents = dataSourceParentLabel(dataSource);
  return parents ? `${dataSource.name} · ${parents}` : dataSource.name;
}

/** Return the backend-persisted platform used for analysis routing. */
export function inferDataSourcePlatform(dataSource: DataSourceSummary): DataSourcePlatform {
  return dataSource.platform;
}

export function dataSourcePlatformLabel(dataSource: DataSourceSummary): string {
  switch (inferDataSourcePlatform(dataSource)) {
    case 'windows':
      return 'Windows';
    case 'android':
      return 'Android';
    default:
      return 'Linux';
  }
}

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
