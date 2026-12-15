import type {
  FileTreeNode as CatalogNode,
  FileEntryRow as CatalogRow,
  FileRowsPage as CatalogPage,
  FileChildrenPage as CatalogChildren,
  FileJumpContext as CatalogJump,
  FileExtractionResult as ExtractionResult,
} from '@/gen/proto/meow/evidence/v1/catalog_pb';
import type { EvidenceRef } from './evidenceReference';

export type FileTreeNode = Omit<CatalogNode, '$typeName' | 'entryType' | 'encrypted'> & {
  entryType?: 'file' | 'directory';
  encrypted?: boolean;
};

export type FileEntryRow = Omit<CatalogRow, '$typeName' | 'entryType' | 'evidenceRef'> & {
  entryType: 'file' | 'directory';
  evidenceRef: EvidenceRef;
};

export type FileRowsPage = Omit<CatalogPage, '$typeName' | 'rows' | 'totalCount' | 'offset'> & {
  rows: FileEntryRow[];
  totalCount: number;
  offset: number;
};

export type FileChildrenPage = Omit<CatalogChildren, '$typeName' | 'children' | 'totalCount' | 'offset'> & {
  children: FileTreeNode[];
  totalCount: number;
  offset: number;
};

export type FileJumpContext = Omit<
  CatalogJump,
  '$typeName' | 'target' | 'directory' | 'ancestorNodes' | 'rowOffset'
> & {
  target: FileEntryRow;
  directory: FileEntryRow;
  ancestorNodes: FileTreeNode[];
  rowOffset: number;
};

export type FileExtractionResult = Omit<ExtractionResult, '$typeName' | 'fileRef'> & {
  fileRef: EvidenceRef;
};
