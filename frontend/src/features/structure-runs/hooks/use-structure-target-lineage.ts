import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { toJson } from '@bufbuild/protobuf';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { useTranslation } from 'react-i18next';
import type { StructureTarget } from '@/types/structureRun';
import { getEvidenceLineage } from '@/lib/api/evidenceLineage';
import { lineageErrorText, lineageRows } from '../lineage-model';
import {
  lineageRequest,
  lineageScopeKey,
  lineageSubjectChoices,
  nextLineagePositions,
  projectLineagePage,
  type LineagePosition,
  type LineageScope,
} from '../lineage-page';

interface Selection {
  scope: string;
  targetId: string;
  index: number;
  direction: 'forward' | 'reverse';
  includeExecution: boolean;
}

export function useStructureTargetLineage(
  scope: LineageScope | undefined,
  targets: StructureTarget[],
  enabled: boolean,
) {
  const { t } = useTranslation();
  const [selection, setSelection] = useState<Selection>();
  const [generation, setGeneration] = useState(0);
  const [navigation, setNavigation] = useState<{ identity: string; positions: LineagePosition[]; index: number }>();
  const scopeKey = scope ? lineageScopeKey(scope) : '';
  const selected = selection?.scope === scopeKey ? selection : undefined;
  const target = targets.find((target) => target.targetId === selected?.targetId);
  const subjects = target ? lineageSubjectChoices(target) : [];
  const subject = selected && subjects[selected.index]?.subject;
  const querySelection =
    selected && subject
      ? {
          subject,
          direction: selected.direction,
          includeExecution: selected.includeExecution,
        }
      : undefined;
  const identity = querySelection
    ? JSON.stringify([
        scopeKey,
        selected?.targetId,
        toJson(EvidenceRefSchema, querySelection.subject),
        querySelection.direction,
        querySelection.includeExecution,
        generation,
      ])
    : '';
  const history = navigation?.identity === identity ? navigation : { identity, positions: [{}], index: 0 };
  const position = history.positions[history.index];
  const query = useQuery({
    queryKey: ['structure-target-lineage', identity, position.cursor ?? null],
    enabled: enabled && !!scope && !!querySelection,
    gcTime: 0,
    staleTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    queryFn: async ({ signal }) => {
      if (!scope || !querySelection) throw new Error('lineage query scope is absent');
      const page = await getEvidenceLineage(lineageRequest(querySelection, position));
      signal.throwIfAborted();
      return projectLineagePage(querySelection, position, page);
    },
    select: (page) => ({ ...page, rows: lineageRows(page.entries, scope!, t) }),
  });
  const update = (patch: Partial<Selection>) => {
    if (selected) setSelection({ ...selected, ...patch });
  };
  return {
    targetId: target?.targetId,
    model: {
      title: t('structureRun.lineage.title'),
      rows: query.data?.rows ?? [],
      errorText: lineageErrorText(query.error, t),
      loadingText: identity && query.isPending ? t('structureRun.lineage.loading') : undefined,
      emptyText: query.data && !query.data.rows.length ? t('structureRun.lineage.empty') : undefined,
      snapshot: query.data
        ? [
            { label: t('structureRun.lineage.manifest'), text: query.data.manifestSha256 },
            { label: t('structureRun.lineage.highWater'), text: query.data.highWater.toString() },
          ]
        : [],
      limits: query.data?.stopReasons.map((reason) => t(`structureRun.lineage.limits.${reason}`)) ?? [],
      labels: {
        previous: t('structureRun.lineage.previous'),
        next: t('structureRun.lineage.next'),
        reload: t('structureRun.lineage.reload'),
        reverse: t('structureRun.lineage.reverse'),
        forward: t('structureRun.lineage.forward'),
        includeExecution: t('structureRun.lineage.includeExecution'),
        hideExecution: t('structureRun.lineage.hideExecution'),
      },
      references: subjects.map((subject, index) => ({
        index,
        label: t(`structureRun.lineage.${subject.source ? 'sourceReference' : 'versionReference'}`, {
          number: index + 1,
        }),
      })),
      referenceIndex: selected?.index,
      direction: selected?.direction,
      includeExecution: selected?.includeExecution ?? false,
    },
    loading: query.isFetching,
    hasPrevious: history.index > 0,
    hasNext: !!query.data?.next,
    select: (target: StructureTarget, open: boolean) =>
      setSelection(
        open && (target.lineageSubjects.length || target.sourceLineageSubjects.length)
          ? {
              scope: scopeKey,
              targetId: target.targetId,
              index: 0,
              direction: lineageSubjectChoices(target)[0].direction,
              includeExecution: false,
            }
          : undefined,
      ),
    selectReference: (index: number) => update({ index, direction: subjects[index].direction }),
    setDirection: (direction: 'forward' | 'reverse') => update({ direction }),
    toggleExecution: () => update({ includeExecution: !selected?.includeExecution }),
    previous: () => {
      if (history.index > 0) setNavigation({ ...history, index: history.index - 1 });
    },
    next: () => {
      if (query.data?.next)
        setNavigation({
          identity,
          positions: nextLineagePositions(history.positions, history.index, query.data),
          index: history.index + 1,
        });
    },
    reload: () => setGeneration((value) => value + 1),
  };
}
