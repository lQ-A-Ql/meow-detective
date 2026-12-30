import { useTranslation } from 'react-i18next';
import { ImportDataSourceDialog } from '@/features/import';
import { useClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { useSourceImportEntry } from '../hooks/useSourceImportEntry';
import { ClusterWorkspace } from '../components/ClusterWorkspace';
import { NetworkTopologyCanvas } from './NetworkTopologyCanvasContainer';

export function InfrastructureContainer() {
  const { t } = useTranslation();
  const model = useClusterWorkspaceModel();
  const entry = useSourceImportEntry();
  return (
    <>
      <ImportDataSourceDialog
        open={entry.open}
        onOpenChange={entry.setOpen}
        onImport={entry.importSource}
        importPending={entry.importPending}
        pickSourcePath={entry.pickSourcePath}
        pickDirectoryPath={entry.pickDirectoryPath}
        listLocalDisks={entry.listLocalDisks}
      />
      <ClusterWorkspace
        model={model}
        onImport={entry.openDialog}
        topologyCanvas={
          <NetworkTopologyCanvas
            nodes={model.nodes}
            edges={model.edges}
            selectedId={model.selectedId}
            onSelect={model.setSelectedId}
            t={t}
            view={model.view}
            zoom={model.zoom}
          />
        }
      />
    </>
  );
}
