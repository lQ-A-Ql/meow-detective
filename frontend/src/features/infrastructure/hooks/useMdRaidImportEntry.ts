import { useCallback, useState } from 'react';
import { useImportDataSource } from '@/features/import';
import { useImportDataSourceDialogModel } from '@/features/import';
import type { ImportDataSourceRequest } from '@/types/models';

export function useMdRaidImportEntry() {
  const importMutation = useImportDataSource();
  const dialog = useImportDataSourceDialogModel();
  const [open, setOpen] = useState(false);
  const openDialog = useCallback(() => setOpen(true), []);

  const importRaidEvidence = useCallback(
    (request: Omit<ImportDataSourceRequest, 'caseId'>) => {
      importMutation.mutate(request, {
        onSuccess: () => setOpen(false),
      });
    },
    [importMutation],
  );

  return {
    open,
    openDialog,
    setOpen,
    importRaidEvidence,
    importPending: importMutation.isPending,
    pickSourcePath: dialog.pickSourcePath,
    pickDirectoryPath: dialog.pickDirectoryPath,
    listLocalDisks: dialog.listLocalDisks,
  };
}
