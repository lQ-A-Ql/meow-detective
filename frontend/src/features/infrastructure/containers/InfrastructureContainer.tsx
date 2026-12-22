import { useTranslation } from 'react-i18next';
import { ImportDataSourceDialog } from '@/features/import';
import { useClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { useMdRaidImportEntry } from '../hooks/useMdRaidImportEntry';
import { ClusterWorkspace } from '../components/ClusterWorkspace';
import { NetworkTopologyCanvas } from './NetworkTopologyCanvasContainer';

export function InfrastructureContainer() {
  const { t } = useTranslation();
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
      <ClusterWorkspace
        model={model}
        onImport={raid.openDialog}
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
