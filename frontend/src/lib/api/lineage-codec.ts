import type {
  Entry,
  Scope,
  NodeSummary,
  FactSummary,
  SupportSummary,
  ExecutionSummary,
  SupportGroup,
  LineagePage,
} from '@/gen/proto/meow/lineage/v1/lineage_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { toBinary } from '@bufbuild/protobuf';
import { evidenceCaseId } from '@/lib/evidence-reference';

export function referenceKey(value: EvidenceRef): string {
  return toBinary(EvidenceRefSchema, value).join(',');
}

export function reference(value: EvidenceRef | undefined) {
  if (!value) throw new Error('Missing lineage reference');
  const target = value.target;
  if (!target.case) throw new Error('Missing lineage reference target');
  const generation =
    target.case === 'file' ||
    target.case === 'artifact' ||
    target.case === 'timeline' ||
    target.case === 'finding' ||
    target.case === 'report' ||
    target.case === 'receipt' ||
    target.case === 'structureTarget'
      ? target.value.generation
      : undefined;
  const source =
    target.case === 'sourceRevision'
      ? target.value
      : target.case === 'observation'
        ? target.value.sourceRevision
        : generation?.sourceRevision;
  const localId =
    target.case === 'file'
      ? target.value.fileEntryId
      : target.case === 'artifact'
        ? target.value.artifactId
        : target.case === 'timeline'
          ? target.value.timelineEventId
          : target.case === 'finding'
            ? target.value.findingId
            : target.case === 'report'
              ? target.value.reportId
              : target.case === 'structureTarget'
                ? target.value.targetId
                : undefined;
  return {
    reference: value,
    key: referenceKey(value),
    kind:
      target.case === 'sourceRevision'
        ? 'source_revision'
        : target.case === 'objectVersion'
          ? 'object_version'
          : target.case === 'structureTarget'
            ? 'target'
            : target.case,
    caseId: evidenceCaseId(value),
    sourceId: source?.sourceId,
    revision: source?.revision,
    generation: generation?.generation,
    localId,
    observationId: target.case === 'observation' ? target.value.observationId : undefined,
    objectVersionId: target.case === 'objectVersion' ? target.value.objectVersionId : undefined,
    assertionVersionId: target.case === 'assertion' ? target.value.versionId : undefined,
    receiptId: target.case === 'receipt' ? target.value.id : undefined,
  };
}

export function scope(value: Scope | undefined) {
  if (!value) throw new Error('Missing lineage scope');
  return value;
}

export function node(value: NodeSummary | undefined) {
  if (!value?.availability) throw new Error('Missing lineage availability');
  return {
    reference: reference(value.reference),
    availability: value.availability.available
      ? { status: 'available' as const }
      : {
          status: 'unavailable' as const,
          gaps: value.availability.gaps.map((gap) => ({ reason: gap.reason, subject: reference(gap.subject) })),
        },
  };
}

export function fact(value: FactSummary | undefined) {
  if (!value) throw new Error('Missing lineage fact');
  return { ...value, subject: reference(value.subject), scope: scope(value.scope) };
}

export function group(value: SupportGroup) {
  const semantics = value.semantics?.semantics;
  if (!semantics?.case) throw new Error('Missing support semantics');
  const projected =
    semantics.case === 'allRequired'
      ? { kind: 'all_required' as const }
      : semantics.case === 'selectedReplica'
        ? {
            kind: 'selected_replica' as const,
            selectionWitnessSha256: semantics.value.selectionWitnessSha256,
            selected: reference(semantics.value.selected),
          }
        : { kind: 'native_recovery' as const, ...semantics.value };
  return { ...value, scope: scope(value.scope), semantics: projected };
}

export function support(value: SupportSummary | undefined) {
  if (!value?.assertion) throw new Error('Missing lineage support assertion');
  return {
    ...value,
    assertionVersionId: value.assertion.versionId,
    subject: reference(value.subject),
    input: reference(value.input),
    group: value.group && group(value.group),
    member: value.member && { ...value.member, scope: scope(value.member.scope) },
  };
}

export function execution(value: ExecutionSummary | undefined) {
  if (!value?.receipt) throw new Error('Missing execution receipt');
  return {
    ...value,
    receiptId: value.receipt.id,
    subject: reference(value.subject),
    scope: scope(value.scope),
  };
}

export function entry(value: Entry) {
  switch (value.entry.case) {
    case 'node':
      return { ...value.entry.value, kind: 'node' as const, summary: node(value.entry.value.summary) };
    case 'fact': {
      const identity = value.entry.value.identity;
      if (!identity) throw new Error('Missing lineage assertion identity');
      return { ...value.entry.value, identity, kind: 'fact' as const, summary: fact(value.entry.value.summary) };
    }
    case 'support':
      return { ...value.entry.value, kind: 'support' as const, summary: support(value.entry.value.summary) };
    case 'execution':
      return { ...value.entry.value, kind: 'execution' as const, summary: execution(value.entry.value.summary) };
    default:
      throw new Error('Missing lineage entry');
  }
}

export function page(value: LineagePage) {
  if (!value.subject) throw new Error('Missing lineage subject');
  return { ...value, subject: value.subject, entries: value.entries.map(entry) };
}
