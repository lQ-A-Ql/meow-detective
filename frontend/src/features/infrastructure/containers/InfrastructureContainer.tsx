import { useTranslation } from 'react-i18next';
import { ImportDataSourceDialog } from '@/features/import';
import { useCurrentCase } from '@/lib/query/case-session';
import { useClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { useSourceImportEntry } from '../hooks/useSourceImportEntry';
import { ClusterWorkspace } from '../components/ClusterWorkspace';
import { NetworkTopologyCanvas } from './NetworkTopologyCanvasContainer';

export function InfrastructureContainer() {
  const caseId = useCurrentCase().data?.id;
  return <CaseInfrastructure key={caseId} caseId={caseId} />;
}

function CaseInfrastructure({ caseId }: { caseId: string | undefined }) {
  const { t } = useTranslation();
  const model = useClusterWorkspaceModel(caseId);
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
            onZoomChange={model.setZoom}
            fitVersion={model.fitVersion}
          />
        }
      />
    </>
  );
}
