import type { FileEntryRow, FileTreeNode, FileRowsPage, FileChildrenPage, FileJumpContext } from '@/types/models';
import type {
  FileEntryRow as CatalogRow,
  FileTreeNode as CatalogNode,
  FileRowsPage as CatalogPage,
  FileChildrenPage as CatalogChildren,
  FileJumpContext as CatalogJump,
} from '@/gen/proto/meow/evidence/v1/catalog_pb';
import { FileSortKey, FileSortDirection } from '@/gen/proto/meow/evidence/v1/catalog_pb';
import { requireFileReference } from '@/lib/evidence-reference';
import type { FileSortKey as SortKey, FileSortDirection as SortDirection } from '@/lib/file-sort';

function pageIndex(value: bigint): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER)) throw new RangeError('Directory page index exceeds the UI range');
  return Number(value);
}

function entryType(value: string): 'file' | 'directory' {
  if (value !== 'file' && value !== 'directory') throw new Error('Catalog entry kind is invalid');
  return value;
}

export function catalogRow(value: CatalogRow): FileEntryRow {
  return { ...value, entryType: entryType(value.entryType), evidenceRef: requireFileReference(value.evidenceRef) };
}

export function catalogNode(value: CatalogNode): FileTreeNode {
  return {
    ...value,
    entryType: value.entryType === undefined ? undefined : entryType(value.entryType),
    evidenceRef: requireFileReference(value.evidenceRef),
  };
}

export function catalogPage(value: CatalogPage): FileRowsPage {
  return {
    ...value,
    rows: value.rows.map(catalogRow),
    totalCount: pageIndex(value.totalCount),
    offset: pageIndex(value.offset),
  };
}

export function catalogChildren(value: CatalogChildren): FileChildrenPage {
  return {
    ...value,
    children: value.children.map(catalogNode),
    totalCount: pageIndex(value.totalCount),
    offset: pageIndex(value.offset),
  };
}

export function catalogJump(value: CatalogJump): FileJumpContext {
  if (!value.target || !value.directory) throw new Error('File jump context is incomplete');
  return {
    ...value,
    target: catalogRow(value.target),
    directory: catalogRow(value.directory),
    ancestorNodes: value.ancestorNodes.map(catalogNode),
    rowOffset: pageIndex(value.rowOffset),
  };
}

export function catalogSortKey(value: SortKey): FileSortKey {
  return {
    name: FileSortKey.NAME,
    size: FileSortKey.SIZE,
    modifiedAt: FileSortKey.MODIFIED_AT,
    ext: FileSortKey.EXT,
  }[value];
}

export function catalogSortDirection(value: SortDirection): FileSortDirection {
  return value === 'asc' ? FileSortDirection.ASC : FileSortDirection.DESC;
}
