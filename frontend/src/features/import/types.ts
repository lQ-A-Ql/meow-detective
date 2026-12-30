import type { ImportDataSourceRequest, LocalDisk } from '@/types/models';

export type Step = 'platform' | 'source' | 'config' | 'confirm';

export interface ImportDataSourceDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onImport: (request: Omit<ImportDataSourceRequest, 'caseId'>) => void;
  importPending: boolean;
  pickSourcePath: (filterName: string) => Promise<string | undefined>;
  pickDirectoryPath: () => Promise<string | undefined>;
  listLocalDisks?: () => Promise<LocalDisk[]>;
}
