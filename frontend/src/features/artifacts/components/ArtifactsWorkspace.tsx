import { useMemo } from 'react';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { Tooltip } from '@/app/components/ui/tooltip';

import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Badge } from '@/app/components/ui/badge';
import { evidenceReferenceKey } from '@/lib/evidence-reference';
import { InspectorPane, InspectorSection, InspectorValue } from '@/components/layout/InspectorPane';
import { ContextBar } from '@/components/layout/ContextBar';
import { DenseColumn, DenseDataTable } from '@/components/tables/DenseDataTable';
import { DenseDataTableFrame } from '@/components/tables/DenseDataTableFrame';
import { KeyValueField } from '@/components/data-display';
import type { ArtifactsWorkspaceModel } from '@/features/artifacts/use-artifacts-workspace-model';
import type { ArtifactRow } from '@/types/models';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';
import { CapabilityProgressPanel } from '@/features/capability';

interface ArtifactsWorkspaceProps {
  model: ArtifactsWorkspaceModel;
}

/** Pure artifact presentation surface. Query, selection, and navigation behavior stay in the model. */
export function ArtifactsWorkspace({ model }: ArtifactsWorkspaceProps) {
  const { t } = useTranslation();
  const columns = useMemo<DenseColumn<ArtifactRow>[]>(
    () => [
      {
        key: 'title',
        title: t('artifacts.columns.familyPath', { family: model.selectedArtifactFamily }),
        className: 'w-[38%] text-forensics-muted',
        render: (row) => row.title,
      },
      {
        key: 'summary',
        title: t('artifacts.columns.targetPath'),
        className: 'w-[34%] text-forensics-text-secondary',
        render: (row) => row.summary.replace(`${t('artifacts.columns.targetPath')}: `, ''),
      },
      {
        key: 'createdAt',
        title: t('artifacts.columns.createdAt'),
        className: 'w-40 text-forensics-muted-light',
        render: (row) => row.createdAt,
      },
      {
        key: 'args',
        title: t('artifacts.columns.arguments'),
        className: 'text-forensics-text-tertiary',
        render: (row) => String(row.attrs.arguments ?? '-'),
      },
    ],
    [model.selectedArtifactFamily, t],
  );

  return (
    <WorkspaceFrame>
      <WorkspaceCard className="flex flex-1 flex-col">
        <ContextBar>
          <div className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto scrollbar-none">
            {model.families.map(({ family, count }) => (
              <Button
                key={family}
                type="button"
                shape="pill"
                variant="forensicsOutline"
                size="xs"
                aria-pressed={model.selectedArtifactFamily === family}
                onClick={() => model.selectArtifactFamily(family)}
                className="shrink-0 whitespace-nowrap font-mono"
              >
                <ActionIcon name="list" />
                {family}{' '}
                <span
                  className={
                    model.selectedArtifactFamily === family ? 'text-forensics-paper/75' : 'text-forensics-muted-lighter'
                  }
                >
                  {count}
                </span>
              </Button>
            ))}
          </div>
        </ContextBar>
        {model.artifactsCapabilities.length ? (
          <CapabilityProgressPanel
            rows={model.artifactsCapabilities}
            sources={model.dataSources}
            onAction={model.retryArtifactsCapability}
            pendingSourceId={model.retryingArtifactsSourceId}
            errors={model.artifactsRetryErrors}
            action="retry"
            testId="artifacts-capability-progress"
          />
        ) : null}
        {model.systemdStateCounts ? (
          <div className="flex flex-wrap gap-3 border-b border-forensics-divider px-4 py-2 font-mono text-[10px] text-forensics-muted">
            {['enabled', 'disabled', 'masked', 'static'].map((state) => (
              <span key={state}>
                {t(`artifacts.systemd.states.${state}`)}: {model.systemdStateCounts?.[state] ?? 0}
              </span>
            ))}
          </div>
        ) : null}
        <div className="flex min-h-0 flex-1 overflow-hidden">
          <div className="flex min-h-0 min-w-0 flex-1 flex-col border-r border-forensics-border">
            <DenseDataTableFrame layout="fill" variant="plain">
              <DenseDataTable<ArtifactRow>
                rows={model.tableRows}
                getRowKey={(row) => evidenceReferenceKey(row.evidenceRef)}
                selectedRowKey={evidenceReferenceKey(model.selectedArtifact?.evidenceRef)}
                onRowClick={model.onArtifactRowClick}
                emptyTitle={t('artifacts.emptyTitle')}
                emptyDescription={t('artifacts.emptyDescription')}
                columns={columns}
                loadContextKey={model.loadContextKey}
                loadStateKey={model.loadStateKey}
                onReachEnd={model.loadNextPage}
                onRetryLoadMore={model.retry}
                hasMore={model.hasMore}
                loadingMore={model.loadingMore}
                loadMoreFailed={model.loadMoreFailed}
                initialLoadFailed={model.initialLoadFailed}
                onRetryInitialLoad={model.retry}
                emptyAction={
                  model.selectedArtifactFamily ? (
                    <Tooltip content={t('artifacts.clearFamily')}>
                      <Button
                        aria-label={t('artifacts.clearFamily')}
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => model.selectArtifactFamily('')}
                      >
                        <ActionIcon name="close" />
                      </Button>
                    </Tooltip>
                  ) : undefined
                }
              />
            </DenseDataTableFrame>
          </div>
          <InspectorPane
            kind={t('inspectorKind.artifact')}
            title={t('artifacts.inspector.title')}
            subtitle={
              model.selectedArtifact
                ? `${model.selectedArtifact.artifactType} / ${model.selectedArtifact.id}`
                : t('artifacts.inspector.none')
            }
            widthClassName="w-80"
          >
            <div className="space-y-5">
              {model.selectedResultPublication && (
                <Badge>{t(`resultPublication.${model.selectedResultPublication}`)}</Badge>
              )}
              <InspectorSection title={t('artifacts.inspector.targetPath')}>
                <InspectorValue value={String(model.selectedArtifact?.attrs.targetPath ?? '-')} mono strong />
              </InspectorSection>
              <InspectorSection title={t('artifacts.inspector.attributes')}>
                <div className="space-y-2 font-mono text-[10px]">
                  <KeyValueField
                    label={t('artifacts.fields.driveType')}
                    value={String(model.selectedArtifact?.attrs.driveType ?? '-')}
                  />
                  <KeyValueField
                    label={t('artifacts.fields.volumeSerial')}
                    value={String(model.selectedArtifact?.attrs.volumeSerial ?? '-')}
                  />
                  <KeyValueField
                    label={t('artifacts.fields.machineId')}
                    value={String(model.selectedArtifact?.attrs.machineId ?? '-')}
                  />
                </div>
              </InspectorSection>
              <InspectorSection title={t('artifacts.inspector.context')}>
                <InspectorValue value={model.selectedArtifact?.title ?? '-'} mono />
              </InspectorSection>
              <InspectorSection title={t('artifacts.inspector.actions')}>
                <div className="space-y-2">
                  <Tooltip content={t('artifacts.actions.openSource')}>
                    <Button
                      aria-label={t('artifacts.actions.openSource')}
                      type="button"
                      variant="forensicsSurface"
                      size="xs"
                      onClick={() => model.openArtifactSource(model.selectedArtifact)}
                      disabled={!model.selectedArtifact?.sourceRef}
                      className="font-light"
                    >
                      <ActionIcon name="list" />
                    </Button>
                  </Tooltip>
                  <Tooltip content={t('artifacts.actions.openTimeline')}>
                    <Button
                      aria-label={t('artifacts.actions.openTimeline')}
                      type="button"
                      variant="forensicsSurface"
                      size="xs"
                      onClick={() => model.openArtifactTimeline(model.selectedArtifact)}
                      disabled={!model.selectedArtifact?.sourceRef}
                    >
                      <ActionIcon name="history" />
                    </Button>
                  </Tooltip>
                </div>
              </InspectorSection>
            </div>
          </InspectorPane>
        </div>
      </WorkspaceCard>
    </WorkspaceFrame>
  );
}
