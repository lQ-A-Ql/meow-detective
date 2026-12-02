import type { TFunction } from 'i18next';
import type {
  StructureByteRange,
  StructureCoverageClock,
  StructureCoverageContext,
  StructureCoverageSelector,
  StructureCoverageSummary,
  StructureCoverageVersion,
  StructureKeyBoundary,
  StructureKeyRange,
  StructureRuntimeComponent,
  StructureSequenceRange,
  StructureTargetKeyRange,
} from '@/types/structureCoverage';

export interface StructureCoverageField {
  label: string;
  text: string;
}

export interface StructureCoverageGroup {
  label: string;
  lines: string[];
}

export interface StructureCoverageModel {
  title: string;
  completion: string;
  fields: StructureCoverageField[];
  groups: StructureCoverageGroup[];
  detailsLabel: string;
}

export function coverageSummaryModel(summary: StructureCoverageSummary, t: TFunction): StructureCoverageModel {
  const data = summary.coverage;
  const field = (name: string, text: string): StructureCoverageField => ({
    label: t(`structureRun.coverage.${name}`),
    text,
  });
  const model: StructureCoverageModel = {
    title: t(`structureRun.coverage.spaces.${data.space}`),
    completion: t(
      `structureRun.coverage.${data.space === 'unresolved' ? 'unresolved' : summary.complete ? 'complete' : 'incomplete'}`,
    ),
    fields: [],
    groups: [],
    detailsLabel: t('structureRun.coverage.rangesAndIdentity'),
  };
  if ('context' in data) model.fields.push(...contextFields(data.context, t));
  switch (data.space) {
    case 'bytes':
      model.fields.push(
        ...[
          ['targetSize', data.targetSize],
          ['requestedBytes', data.requestedBytes],
          ['verifiedBytes', data.verifiedBytes],
          ['nativeHoleBytes', data.nativeHoleBytes],
          ['unknownBytes', data.unknownBytes],
          ['unreadableBytes', data.unreadableBytes],
        ].map(([name, value]) => field(name, t('structureRun.coverage.byteCount', { value }))),
      );
      model.groups = rangeGroups(
        [
          ['requested', data.requested],
          ['verified', data.verified],
          ['nativeHoles', data.nativeHoles],
          ['unknown', data.unknown],
          ['unreadable', data.unreadable],
        ],
        (range) => byteRange(range, t),
        t,
      );
      break;
    case 'namespace':
      model.fields.push(
        field('verifiedObjects', data.verifiedObjects),
        field('verifiedPages', data.verifiedPages),
        field('observedPages', data.observedPages),
        field('eof', t(`structureRun.coverage.${data.verifiedEof ? 'verifiedEof' : 'eofNotEstablished'}`)),
        field('rootId', data.rootId),
        field('querySha256', data.querySha256),
        field('orderingId', data.orderingId),
      );
      if (data.eofWitnessSha256) model.fields.push(field('eofWitness', data.eofWitnessSha256));
      if (data.nextCursor) model.fields.push(field('nextCursor', data.nextCursor));
      break;
    case 'keys':
      model.fields.push(
        field('comparatorId', data.comparatorId),
        field('sortKeyEncodingId', data.sortKeyEncodingId),
        field('orderingWitness', data.orderingWitnessSha256),
      );
      model.groups = rangeGroups(
        [
          ['requested', data.requested],
          ['verified', data.verified],
          ['tombstones', data.tombstones],
          ['unknown', data.unknown],
          ['unreadable', data.unreadable],
        ],
        (range) => keyRange(range, t),
        t,
      );
      break;
    case 'events':
      model.fields.push(
        field('sequenceDomain', data.sequenceDomain),
        field('orderingId', data.nativeOrderingId),
        field('ordering', t(`structureRun.coverage.orderings.${data.ordering}`)),
      );
      for (const [name, clock] of [
        ['eventClock', data.eventClock],
        ['observationClock', data.observationClock],
        ['receiptClock', data.receiptClock],
      ] as const) {
        if (clock) model.fields.push(field(name, clockText(clock, t)));
      }
      model.groups = rangeGroups(
        [
          ['requested', data.requested],
          ['verified', data.verified],
          ['nativeGaps', data.nativeGaps],
          ['unknown', data.unknown],
          ['unreadable', data.unreadable],
        ],
        (range) => sequenceRange(range, t),
        t,
      );
      break;
    case 'runtime':
      model.fields.push(
        ...[
          ['snapshotId', data.snapshotId],
          ['requestedComponents', data.requestedComponents],
          ['capturedComponents', data.capturedComponents],
          ['notCapturedComponents', data.notCapturedComponents],
          ['unavailableComponents', data.unavailableComponents],
          ['unknownComponents', data.unknownComponents],
        ].map(([name, value]) => field(name, value)),
      );
      model.groups = rangeGroups(
        [
          ['requested', data.requested],
          ['captured', data.captured],
          ['notCaptured', data.notCaptured],
          ['unavailable', data.unavailable],
          ['unknown', data.unknown],
        ],
        (component) => runtimeComponent(component, t),
        t,
      );
      break;
    case 'unresolved':
      model.fields = selectorFields(data.selector, t);
      model.groups = [{ label: t('structureRun.coverage.originalSelector'), lines: [data.selectorJson] }];
      break;
  }
  return model;
}

function rangeGroups<T>(groups: [string, T[]][], format: (value: T) => string, t: TFunction): StructureCoverageGroup[] {
  return groups.map(([name, ranges]) => ({
    label: t(`structureRun.coverage.portions.${name}`),
    lines: ranges.length ? ranges.map(format) : [t('structureRun.coverage.noRanges')],
  }));
}

function byteRange(range: StructureByteRange, t: TFunction): string {
  return t('structureRun.coverage.byteRange', { start: range.start, length: range.length });
}

function contextFields(context: StructureCoverageContext, t: TFunction): StructureCoverageField[] {
  return [
    { label: t('structureRun.coverage.viewId'), text: context.viewId },
    { label: t('structureRun.coverage.nativeNamespace'), text: context.nativeNamespace },
    ...versionFields(context.version, t),
  ];
}

function versionFields(version: StructureCoverageVersion, t: TFunction): StructureCoverageField[] {
  return [
    { label: t('structureRun.coverage.adapterId'), text: version.adapterId },
    { label: t('structureRun.coverage.nativeKind'), text: version.nativeKind },
    { label: t('structureRun.coverage.nativeVersion'), text: version.nativeValue },
    { label: t('structureRun.coverage.versionWitness'), text: version.witnessSha256 },
  ];
}

function keyBoundary(boundary: StructureKeyBoundary, t: TFunction): string {
  switch (boundary.kind) {
    case 'unbounded_start':
      return t('structureRun.coverage.unboundedStart');
    case 'unbounded_end':
      return t('structureRun.coverage.unboundedEnd');
    default:
      return t(`structureRun.coverage.${boundary.kind === 'before' ? 'beforeKey' : 'afterKey'}`, {
        key: boundary.nativeKeyHex || t('structureRun.coverage.emptyKey'),
        sortKey: boundary.sortKeyHex || t('structureRun.coverage.emptyKey'),
      });
  }
}

function keyRange(range: StructureKeyRange, t: TFunction): string {
  return t('structureRun.coverage.interval', {
    lower: keyBoundary(range.lower, t),
    upper: keyBoundary(range.upper, t),
  });
}

function sequenceRange(range: StructureSequenceRange, t: TFunction): string {
  return t('structureRun.coverage.sequenceRange', { first: range.first, last: range.lastInclusive });
}

function runtimeComponent(component: StructureRuntimeComponent, t: TFunction): string {
  switch (component.kind) {
    case 'process':
      return t('structureRun.coverage.process', { id: component.processId });
    case 'memory_region':
      return t('structureRun.coverage.memoryRegion', { id: component.processId, range: byteRange(component.range, t) });
    case 'native_state':
      return t('structureRun.coverage.nativeState', { kind: component.nativeKind, id: component.nativeId });
  }
}

function clockText(clock: StructureCoverageClock, t: TFunction): string {
  const basis =
    clock.kind === 'fixed_offset'
      ? t('structureRun.coverage.clockOffset', { seconds: clock.seconds })
      : clock.kind === 'monotonic'
        ? t('structureRun.coverage.clockMonotonic', { id: clock.clockId })
        : t(`structureRun.coverage.clocks.${clock.kind}`);
  return clock.uncertaintyNanoseconds === undefined
    ? basis
    : t('structureRun.coverage.clockUncertainty', { basis, value: clock.uncertaintyNanoseconds });
}

function selectorFields(selector: StructureCoverageSelector, t: TFunction): StructureCoverageField[] {
  const field = (name: string, text: string): StructureCoverageField => ({
    label: t(`structureRun.coverage.${name}`),
    text,
  });
  const fields = [
    field('selectorKind', t(`structureRun.coverage.selectors.${selector.kind}`)),
    field('viewId', selector.viewId),
  ];
  switch (selector.kind) {
    case 'block':
      fields.push(field('unresolvedRequest', byteRange(selector.range, t)));
      break;
    case 'file':
      fields.push(field('fileEntryId', selector.fileEntryId), field('snapshotId', selector.namespaceSnapshot));
      if (selector.stream !== undefined) fields.push(field('stream', selector.stream));
      fields.push(
        field(
          'unresolvedRequest',
          selector.range ? byteRange(selector.range, t) : t('structureRun.coverage.entireFile'),
        ),
      );
      break;
    case 'object':
      fields.push(
        field('nativeNamespace', selector.nativeNamespace),
        field('objectId', selector.objectId),
        field('objectVersion', selector.objectVersion),
      );
      fields.push(
        field(
          'unresolvedRequest',
          selector.range ? byteRange(selector.range, t) : t('structureRun.coverage.entireObject'),
        ),
      );
      break;
    case 'key':
      fields.push(field('nativeNamespace', selector.nativeNamespace), ...versionFields(selector.boundary, t));
      fields.push(field('unresolvedRequest', targetKeyRange(selector.range, t)));
      break;
    case 'namespace':
      fields.push(
        field('snapshotId', selector.namespaceSnapshot),
        field('rootId', selector.rootId),
        field('query', selector.queryJson),
      );
      break;
    case 'event':
      fields.push(field('sequenceDomain', selector.sequenceDomain), ...versionFields(selector.boundary, t));
      fields.push(field('ordering', t(`structureRun.coverage.orderings.${selector.ordering}`)));
      fields.push(
        field(
          'unresolvedRequest',
          t('structureRun.coverage.sequenceRange', {
            first: selector.first ?? t('structureRun.coverage.unboundedStart'),
            last: selector.lastInclusive ?? t('structureRun.coverage.unboundedEnd'),
          }),
        ),
      );
      if (selector.timeJson) fields.push(field('timeRange', selector.timeJson));
      break;
    case 'runtime':
      fields.push(
        field('snapshotId', selector.snapshotId),
        field('stateKind', selector.stateKind),
        field('runtimeScope', t(`structureRun.coverage.runtimeScopes.${selector.scope.kind}`)),
      );
      if (selector.scope.kind === 'process') fields.push(field('processId', selector.scope.processId));
      if (selector.scope.kind === 'region') {
        fields.push(field('regionId', selector.scope.regionId));
        if (selector.scope.processId !== undefined) fields.push(field('processId', selector.scope.processId));
        if (selector.scope.range) fields.push(field('unresolvedRequest', byteRange(selector.scope.range, t)));
      }
      break;
  }
  return fields;
}

function targetKeyRange(range: StructureTargetKeyRange, t: TFunction): string {
  if (range.kind === 'all') return t('structureRun.coverage.allKeys');
  if (range.kind === 'exact')
    return t('structureRun.coverage.exactKey', { key: range.keyHex || t('structureRun.coverage.emptyKey') });
  const bound = (key: string | undefined, inclusive: boolean | undefined, unbounded: string) =>
    key === undefined
      ? t(`structureRun.coverage.${unbounded}`)
      : t(`structureRun.coverage.${inclusive ? 'inclusiveKey' : 'exclusiveKey'}`, {
          key: key || t('structureRun.coverage.emptyKey'),
        });
  return t('structureRun.coverage.keyInterval', {
    lower: bound(range.lowerKeyHex, range.lowerInclusive, 'unboundedStart'),
    upper: bound(range.upperKeyHex, range.upperInclusive, 'unboundedEnd'),
    ordering: range.comparatorId ?? t(`structureRun.coverage.keyOrderings.${range.ordering}`),
  });
}
