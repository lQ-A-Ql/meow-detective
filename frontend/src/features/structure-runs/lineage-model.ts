import type { TFunction } from 'i18next';
import type { EvidenceLineageEntry } from '@/types/evidenceLineage';
import type { EvidenceLineageSupportSummary } from '@/types/evidenceLineageSummary';
import { isApiErrorDto } from '@/lib/errors';
import { coverageSummaryModel, type StructureCoverageModel } from './coverage-summary';
import { lineageField as field, lineageWord, referenceFields, scopeFields, type LineageField } from './lineage-fields';
import { exactLineageInteger, LineagePageError, type LineageScope } from './lineage-page';
import { toJsonString } from '@bufbuild/protobuf';
import { NativeVersionSchema } from '@/gen/proto/meow/structure/operations/v1/operations_pb';

export interface LineageRow {
  key: string;
  title: string;
  badge?: { text: string; conflict: boolean };
  fields: LineageField[];
  groups: { title: string; lines: string[] }[];
  coverage?: StructureCoverageModel;
}

function fieldLines(fields: LineageField[]): string[] {
  return fields.map(({ label, text }) => `${label}: ${text}`);
}

function supportRow(summary: EvidenceLineageSupportSummary, scope: LineageScope, t: TFunction): LineageRow {
  const fields = [
    field('relation', lineageWord('relations', summary.relation, t), t),
    field('required', t(`structureRun.lineage.${summary.required ? 'requiredInput' : 'otherSupport'}`), t),
    field('assertionVersionId', summary.assertionVersionId, t),
    ...referenceFields(summary.input, scope.caseId, t),
  ];
  if (summary.member) {
    fields.push(field('role', summary.member.role, t), ...scopeFields(summary.member.scope, t));
    if (summary.member.slot !== undefined) fields.push(field('slot', summary.member.slot.toString(), t));
  }
  const groups: LineageRow['groups'] = [];
  if (summary.group) {
    const group = summary.group;
    const semantics = group.semantics;
    const lines = [
      ...fieldLines([
        field('groupId', group.groupId, t),
        field('memberCount', exactLineageInteger(group.memberCount), t),
        ...scopeFields(group.scope, t),
      ]),
    ];
    if (!['all_required', 'selected_replica', 'native_recovery'].includes(semantics.kind)) {
      throw new LineagePageError('invalid_page');
    }
    if (semantics.kind === 'selected_replica') {
      lines.push(...fieldLines(referenceFields(semantics.selected, scope.caseId, t)));
      lines.push(...fieldLines([field('selectionWitness', semantics.selectionWitnessSha256, t)]));
    } else if (semantics.kind === 'native_recovery') {
      lines.push(
        ...fieldLines([
          field('algorithm', semantics.algorithmId, t),
          field('algorithmVersion', semantics.algorithmVersion, t),
          field('parameters', semantics.parametersSha256, t),
          field('versionWitness', semantics.versionWitnessSha256, t),
          ...semantics.versionConditions.map((value) => field('versionCondition', value, t)),
        ]),
      );
    }
    groups.push({ title: t(`structureRun.lineage.semantics.${semantics.kind}`), lines });
  }
  return { key: `support:${summary.linkId}`, title: t('structureRun.lineage.support'), fields, groups };
}

export function lineageRows(entries: EvidenceLineageEntry[], scope: LineageScope, t: TFunction): LineageRow[] {
  return entries.map((entry): LineageRow => {
    switch (entry.kind) {
      case 'node': {
        const summary = entry.summary;
        const availability = summary.availability;
        if (!['available', 'unavailable'].includes(availability.status)) throw new LineagePageError('invalid_page');
        return {
          key: `node:${summary.reference.key}`,
          title: t('structureRun.lineage.reference'),
          fields: [
            ...referenceFields(summary.reference, scope.caseId, t),
            field('availability', t(`structureRun.lineage.${availability.status}Status`), t),
            field('registeredLink', t(`structureRun.lineage.${entry.linked ? 'linked' : 'unlinked'}`), t),
          ],
          groups:
            availability.status === 'available'
              ? []
              : [
                  {
                    title: t('structureRun.lineage.gaps'),
                    lines: availability.gaps.flatMap((gap) => [
                      lineageWord('unavailable', gap.reason, t),
                      ...fieldLines(referenceFields(gap.subject, scope.caseId, t)),
                    ]),
                  },
                ],
        };
      }
      case 'fact': {
        const summary = entry.summary;
        return {
          key: JSON.stringify(['fact', entry.identity.caseId, entry.identity.logicalKey, entry.identity.versionId]),
          title: t('structureRun.lineage.assessment'),
          badge: {
            text: lineageWord('confidence', summary.confidence, t),
            conflict: summary.confidence === 'conflicted',
          },
          fields: [
            field('predicate', summary.predicate, t),
            ...referenceFields(summary.subject, scope.caseId, t),
            ...scopeFields(summary.scope, t),
            field('ledgerSequence', exactLineageInteger(entry.ledgerSequence), t),
            field('assessmentRule', summary.assessmentRule, t),
            field('parser', summary.parserId, t),
            field('parserVersion', summary.parserVersion, t),
            field('policyVersion', summary.policyVersion, t),
          ],
          groups: summary.nativeVersions.length
            ? [
                {
                  title: t('structureRun.lineage.nativeVersions'),
                  lines: summary.nativeVersions.map((value) => toJsonString(NativeVersionSchema, value)),
                },
              ]
            : [],
        };
      }
      case 'support':
        return supportRow(entry.summary, scope, t);
      case 'execution': {
        const summary = entry.summary;
        return {
          key: `execution:${summary.linkId}`,
          title: t('structureRun.lineage.verificationTitle'),
          fields: [
            field('verificationKind', lineageWord('verification', summary.verificationKind, t), t),
            ...referenceFields(summary.subject, scope.caseId, t),
            field('runId', summary.runId, t),
            field('attemptId', summary.attemptId, t),
            field('workKey', summary.workKey, t),
            field('receiptId', summary.receiptId, t),
            ...scopeFields(summary.scope, t),
          ],
          groups: [],
          coverage: summary.coverage
            ? coverageSummaryModel(summary.coverage, summary.coverageComplete === true, t)
            : undefined,
        };
      }
    }
  });
}

export function lineageErrorText(error: unknown, t: TFunction): string | undefined {
  if (!error) return undefined;
  const expired =
    (error instanceof LineagePageError && error.reason === 'snapshot_changed') ||
    (isApiErrorDto(error) && ['LINEAGE_QUERY_INVALID_CURSOR', 'LINEAGE_QUERY_SNAPSHOT_CHANGED'].includes(error.code));
  return t(`structureRun.lineage.${expired ? 'expired' : 'queryFailed'}`);
}
