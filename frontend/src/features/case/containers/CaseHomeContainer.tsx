import { useTranslation } from 'react-i18next';
import { ConfirmationDialog } from '@/app/components/ui/confirmation-dialog';
import { CaseHomeWorkspace } from '@/features/case/components/CaseHomeWorkspace';
import { CaseWelcomeContainer } from '@/features/case/containers/CaseWelcomeContainer';
import { useCaseHomeModel } from '@/features/case/use-case-home-model';
import { ImportDataSourceDialog } from '@/features/import';
import { StructureRunStatusContainer } from '@/features/structure-runs';

export function CaseHomeContainer() {
  const { t } = useTranslation();
  const model = useCaseHomeModel();
  const deleteTarget = model.deleteTarget;
  const confirmation = (
    <ConfirmationDialog
      open={Boolean(deleteTarget)}
      onOpenChange={(open) => {
        if (!open) model.setDeleteTarget(undefined);
      }}
      title={
        deleteTarget?.kind === 'case'
          ? t('caseHome.confirm.deleteCaseTitle')
          : t('caseHome.confirm.deleteDataSourceTitle')
      }
      description={
        deleteTarget?.kind === 'case' ? (
          <>
            {t('caseHome.confirm.deleteCaseDescription', { name: deleteTarget.value.name })}
            <span className="mt-2 block break-all font-mono">{deleteTarget.value.caseRoot}</span>
          </>
        ) : (
          t('caseHome.confirm.deleteDataSourceDescription', { name: deleteTarget?.value.name ?? '' })
        )
      }
      cancelLabel={t('caseHome.actions.cancel')}
      confirmLabel={t('caseHome.actions.delete')}
      onConfirm={model.confirmDelete}
      destructive
    />
  );

  if (!model.currentCase) {
    return (
      <>
        {confirmation}
        <CaseWelcomeContainer
          caseRoot={model.caseRoot}
          setCaseRoot={model.updateCaseRoot}
          caseName={model.caseName}
          setCaseName={model.setCaseName}
          onCreateCase={model.createCase}
          createPending={model.createCasePending}
          createError={model.createCaseError}
          openCasePath={model.openCasePath}
          setOpenCasePath={model.setOpenCasePath}
          onOpenCase={model.openCase}
          openPending={model.openCasePending}
          openError={model.openCaseError}
          recentCases={model.recentCases}
          onRequestDeleteCase={model.requestDeleteCase}
        />
      </>
    );
  }

  return (
    <CaseHomeWorkspace
      model={model}
      confirmation={confirmation}
      importDialogs={
        <>
          <ImportDataSourceDialog
            open={model.importDialogOpen}
            onOpenChange={model.setImportDialogOpen}
            onImport={model.importDataSource}
            importPending={model.importPending}
            pickSourcePath={model.pickImportSourcePath}
            pickDirectoryPath={model.pickImportDirectoryPath}
            listLocalDisks={model.listLocalDisks}
          />
          <ImportDataSourceDialog
            open={model.raidImportOpen}
            onOpenChange={model.setRaidImportOpen}
            onImport={model.importDataSource}
            importPending={model.importPending}
            pickSourcePath={model.pickImportSourcePath}
            pickDirectoryPath={model.pickImportDirectoryPath}
            listLocalDisks={model.listLocalDisks}
            initialPlatform="linux"
            initialSourceKind="linuxEvidenceSet"
            initialStep="config"
          />
        </>
      }
      renderStructureRun={(runId) => <StructureRunStatusContainer key={runId} runId={runId} />}
    />
  );
}
