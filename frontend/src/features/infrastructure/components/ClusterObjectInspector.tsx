import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { KeyValueField } from '@/components/data-display';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { kindLabel, relationLabel, stateLabel } from '../logic/labels';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';
import { MdRaidEvidencePanel } from './MdRaidEvidencePanel';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function ClusterObjectInspector({ model }: { model: ClusterWorkspaceModel }) {
  const { t } = useTranslation();
  const node = model.selected;
  return (
    <aside className="flex w-80 shrink-0 flex-col border-l border-forensics-divider bg-forensics-surface">
      <div className="border-b border-forensics-divider px-4 py-3 text-xs">{t('clusterWorkspace.inspector')}</div>
      <ScrollArea className="min-h-0 flex-1">
        {node ? (
          <div className="space-y-4 p-4 text-[11px]">
            <div>
              <div className="text-sm text-forensics-text">{node.name}</div>
              <div className="mt-1 text-forensics-muted">{kindLabel(node.kind, t)}</div>
            </div>
            <KeyValueField label={t('clusterWorkspace.status')} value={stateLabel(node.status, t)} />
            <KeyValueField label={t('infrastructure.columns.confidence')} value={stateLabel(node.confidence, t)} />
            <div className="break-all font-mono text-[9px] text-forensics-muted">{node.id}</div>
            {model.selectedRaidArrays.length ? <MdRaidEvidencePanel arrays={model.selectedRaidArrays} t={t} /> : null}
            {model.selectedNetworkFacts.length ? (
              <section className="space-y-2">
                <h2 className="text-[11px] font-medium">{t('clusterWorkspace.networkConfiguration')}</h2>
                {model.selectedNetworkFacts.map((fact) => (
                  <div key={fact.id} className="border-l border-forensics-border pl-2">
                    <div className="break-all font-mono text-[10px]">
                      {fact.subject} · {fact.value}
                    </div>
                    <div className="mt-1 text-[9px] text-forensics-muted">{fact.assertionKind}</div>
                  </div>
                ))}
              </section>
            ) : null}
            <section className="space-y-2">
              <h2 className="text-[11px] font-medium">{t('clusterWorkspace.relationships')}</h2>
              {model.selectedEdges.map((edge, index) => {
                const target = edge.sourceId === node.id ? edge.targetId : edge.sourceId;
                return (
                  <Button
                    key={`${target}:${edge.relationKind}:${index}`}
                    shape="row"
                    size="xs"
                    variant="forensicsGhost"
                    className="h-auto w-full justify-start whitespace-normal text-left"
                    onClick={() => model.setSelectedId(target)}
                  >
                    <span>
                      <span className="block text-forensics-muted">{relationLabel(edge.relationKind, t)}</span>
                      {model.nodeNames.get(target) ?? target}
                    </span>
                  </Button>
                );
              })}
            </section>
            <section className="space-y-2">
              <h2 className="text-[11px] font-medium">{t('clusterWorkspace.evidence')}</h2>
              {model.evidence.map((evidence, index) => (
                <div
                  key={`${evidence.dataSourceId}:${fileReferenceKey(evidence.evidenceRef)}:${evidence.lineNumber}:${index}`}
                  className="space-y-1 border border-forensics-border p-2"
                >
                  <div className="text-forensics-text">{evidence.sourceName}</div>
                  <div className="break-all font-mono text-[10px] text-forensics-muted">{evidence.sourcePath}</div>
                  {evidence.lineNumber !== undefined ? (
                    <div>{t('clusterWorkspace.line', { line: evidence.lineNumber.toString() })}</div>
                  ) : null}
                  <div className="break-all text-[10px] text-forensics-muted">
                    {evidence.parser} · {evidence.assertionKind}
                  </div>
                  {evidence.evidenceRef ? (
                    <Button
                      shape="pill"
                      size="xs"
                      variant="forensicsOutline"
                      onClick={() => model.openEvidence(evidence)}
                    >
                      <ActionIcon name="share" />
                      {t('infrastructure.actions.openFiles')}
                    </Button>
                  ) : null}
                </div>
              ))}
              {!model.evidence.length ? (
                <div className="text-forensics-muted">{t('clusterWorkspace.noEvidence')}</div>
              ) : null}
            </section>
          </div>
        ) : (
          <div className="p-4 text-[11px] text-forensics-muted">{t('clusterWorkspace.selectObject')}</div>
        )}
        {model.diagnostics.length ? (
          <div className="space-y-2 border-t border-forensics-divider p-4 text-[10px] text-forensics-muted">
            {model.diagnostics.map((message, index) => (
              <div key={`${index}:${message}`}>{message}</div>
            ))}
          </div>
        ) : null}
      </ScrollArea>
    </aside>
  );
}
