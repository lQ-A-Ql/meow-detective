import { ImportDataSourceDialog } from '@/features/import/components/ImportDataSourceDialog';
import { useClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { useMdRaidImportEntry } from '../hooks/useMdRaidImportEntry';
import { ClusterWorkspace } from '../components/ClusterWorkspace';

export function InfrastructureContainer() {
  const model = useClusterWorkspaceModel();
  const raid = useMdRaidImportEntry();
  return (
    <>
      <ImportDataSourceDialog
        open={raid.open}
        onOpenChange={raid.setOpen}
        onImport={raid.importRaidEvidence}
        importPending={raid.importPending}
        pickSourcePath={raid.pickSourcePath}
        pickDirectoryPath={raid.pickDirectoryPath}
        listLocalDisks={raid.listLocalDisks}
        initialPlatform="linux"
        initialSourceKind="linuxEvidenceSet"
        initialStep="config"
      />
      <ClusterWorkspace model={model} onImport={raid.openDialog} />
    </>
  );
}
