import type { TFunction } from 'i18next';
import type { EvidenceLineageReference, EvidenceLineageScope } from '@/types/evidenceLineageSummary';
import { exactLineageInteger, LineagePageError } from './lineage-page';

export interface LineageField {
  label: string;
  text: string;
}

const vocabulary = {
  kinds: [
    'source_revision',
    'observation',
    'object_version',
    'file',
    'artifact',
    'timeline',
    'finding',
    'report',
    'receipt',
    'assertion',
    'target',
  ],
  spaces: ['subject', 'bytes', 'namespace', 'keys', 'events', 'runtime', 'relation'],
  confidence: ['candidate', 'corroborated', 'proven', 'conflicted'],
  relations: [
    'content_dependency',
    'required_input',
    'selected_replica',
    'native_recovery',
    'observation',
    'deployment_control',
    'corroboration',
    'conflict',
  ],
  verification: [
    'content_digest',
    'native_checksum',
    'range_coverage',
    'namespace_coverage',
    'key_coverage',
    'event_coverage',
    'runtime_coverage',
    'metadata_analysis',
    'native_consistency',
    'semantic_relation',
    'ledger_consistency',
  ],
  unavailable: [
    'source_deleted',
    'revision_changed',
    'generation_unavailable',
    'receipt_missing',
    'receipt_mismatch',
    'version_conflict',
    'native_version_changed',
    'parser_changed',
    'policy_changed',
    'legacy_unlinked',
    'required_input_unavailable',
    'not_captured',
  ],
};

export function lineageWord(group: keyof typeof vocabulary, value: string, t: TFunction): string {
  if (!vocabulary[group].includes(value)) throw new LineagePageError('invalid_page');
  return t(`structureRun.lineage.${group}.${value}`);
}

export function lineageField(name: string, value: string, t: TFunction): LineageField {
  return { label: t(`structureRun.lineage.${name}`), text: value };
}

export function referenceFields(reference: EvidenceLineageReference, caseId: string, t: TFunction): LineageField[] {
  if (reference.caseId !== caseId) throw new LineagePageError('snapshot_changed');
  const fields = [lineageField('referenceKind', lineageWord('kinds', reference.kind, t), t)];
  const values = [
    ['sourceId', reference.sourceId],
    ['revision', reference.revision === undefined ? undefined : exactLineageInteger(reference.revision)],
    ['generation', reference.generation],
    ['localId', reference.localId],
    ['observationId', reference.observationId],
    ['objectVersionId', reference.objectVersionId],
    ['assertionVersionId', reference.assertionVersionId],
    ['receiptId', reference.receiptId],
  ] as const;
  for (const [name, value] of values) if (value !== undefined) fields.push(lineageField(name, value, t));
  return fields;
}

export function scopeFields(scope: EvidenceLineageScope, t: TFunction): LineageField[] {
  const fields = [lineageField('scope', lineageWord('spaces', scope.space, t), t)];
  if (scope.targetSize !== undefined) fields.push(lineageField('targetSize', exactLineageInteger(scope.targetSize), t));
  if (scope.name !== undefined) fields.push(lineageField('scopeName', scope.name, t));
  if (scope.selectorSha256 !== undefined) fields.push(lineageField('selector', scope.selectorSha256, t));
  if (scope.relationPredicate !== undefined) fields.push(lineageField('predicate', scope.relationPredicate, t));
  for (const range of scope.ranges) {
    fields.push(
      lineageField(
        'range',
        t('structureRun.coverage.byteRange', {
          start: exactLineageInteger(range.start),
          length: exactLineageInteger(range.length),
        }),
        t,
      ),
    );
  }
  return fields;
}
