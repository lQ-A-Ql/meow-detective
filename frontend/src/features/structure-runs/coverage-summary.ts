import type { TFunction } from 'i18next';
import type { TargetCoverage } from '@/gen/proto/meow/structure/coverage/v1/coverage_pb';
import type { ByteRange } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';
import type { CoverageContext } from '@/gen/proto/meow/structure/coverage/context/v1/context_pb';
import type { KeyBoundary, NativeKeyRange } from '@/gen/proto/meow/structure/coverage/keys/v1/keys_pb';
import type { RuntimeComponent } from '@/gen/proto/meow/structure/coverage/runtime/v1/runtime_pb';
import type { EventClock } from '@/gen/proto/meow/structure/coverage/events/v1/events_pb';
import { coverageSelectorFields } from './coverage-selector-fields';
export interface StructureCoverageGroup {
  label: string;
  lines: string[];
}

export interface StructureCoverageModel {
  title: string;
  completion: string;
  fields: { label: string; text: string }[];
  groups: StructureCoverageGroup[];
  detailsLabel: string;
}

function range(value: ByteRange, translate: TFunction) {
  return translate('structureRun.coverage.byteRange', {
    start: value.start.toString(),
    length: value.length.toString(),
  });
}

function contextFields(value: CoverageContext | undefined, translate: TFunction) {
  if (!value?.version) throw new Error('Coverage context is incomplete');
  return [
    ['viewId', value.viewId],
    ['nativeNamespace', value.nativeNamespace],
    ['adapterId', value.version.adapterId],
    ['nativeKind', value.version.nativeKind],
    ['nativeVersion', value.version.nativeValue],
    ['versionWitness', value.version.witnessSha256],
  ].map(([name, text]) => ({ label: translate(`structureRun.coverage.${name}`), text }));
}

function groups<Value>(
  values: [string, Value[]][],
  describe: (value: Value) => string,
  translate: TFunction,
): StructureCoverageGroup[] {
  return values.map(([name, entries]) => ({
    label: translate(`structureRun.coverage.portions.${name}`),
    lines: entries.length ? entries.map(describe) : [translate('structureRun.coverage.noRanges')],
  }));
}

function boundary(value: KeyBoundary | undefined, translate: TFunction): string {
  const bound = value?.boundary;
  if (!bound?.case) throw new Error('Missing key boundary');
  if (bound.case === 'unboundedStart') return translate('structureRun.coverage.unboundedStart');
  if (bound.case === 'unboundedEnd') return translate('structureRun.coverage.unboundedEnd');
  const hex = (bytes: Uint8Array) => Array.from(bytes, (value) => value.toString(16).padStart(2, '0')).join('');
  return translate(`structureRun.coverage.${bound.case === 'before' ? 'beforeKey' : 'afterKey'}`, {
    key: hex(bound.value.nativeKey),
    sortKey: hex(bound.value.sortKey),
  });
}

function keyRange(value: NativeKeyRange, translate: TFunction): string {
  return translate('structureRun.coverage.interval', {
    lower: boundary(value.lower, translate),
    upper: boundary(value.upper, translate),
  });
}

function runtime(value: RuntimeComponent, translate: TFunction): string {
  const component = value.component;
  switch (component.case) {
    case 'processId':
      return translate('structureRun.coverage.process', { id: component.value });
    case 'memoryRegion':
      if (!component.value.range) throw new Error('Missing memory range');
      return translate('structureRun.coverage.memoryRegion', {
        id: component.value.processId,
        range: range(component.value.range, translate),
      });
    case 'nativeState':
      return translate('structureRun.coverage.nativeState', {
        kind: component.value.nativeKind,
        id: component.value.nativeId,
      });
    default:
      throw new Error('Missing runtime component');
  }
}

function clock(value: EventClock, translate: TFunction): string {
  const basis = value.basis;
  switch (basis.case) {
    case 'utc':
      return translate('structureRun.coverage.clocks.utc');
    case 'timezoneUnknown':
      return translate('structureRun.coverage.clocks.timezone_unknown');
    case 'fixedOffsetSeconds':
      return translate('structureRun.coverage.clockOffset', { seconds: basis.value });
    case 'monotonicClockId':
      return translate('structureRun.coverage.clockMonotonic', { id: basis.value });
    default:
      throw new Error('Missing event clock');
  }
}

export function coverageSummaryModel(
  value: TargetCoverage,
  complete: boolean,
  translate: TFunction,
): StructureCoverageModel {
  const coverage = value.coverage;
  if (!coverage.case) throw new Error('Missing target coverage');
  const field = (name: string, text: string | bigint) => ({
    label: translate(`structureRun.coverage.${name}`),
    text: text.toString(),
  });
  const byteField = (name: string, value: bigint) =>
    field(name, translate('structureRun.coverage.byteCount', { value: value.toString() }));
  const model: StructureCoverageModel = {
    title: translate(`structureRun.coverage.spaces.${coverage.case}`),
    completion: translate(
      `structureRun.coverage.${coverage.case === 'unresolved' ? 'unresolved' : complete ? 'complete' : 'incomplete'}`,
    ),
    detailsLabel: translate('structureRun.coverage.rangesAndIdentity'),
    fields: [],
    groups: [],
  };
  switch (coverage.case) {
    case 'bytes': {
      const data = coverage.value;
      const total = (ranges: ByteRange[]) => ranges.reduce((total, range) => total + range.length, 0n);
      model.fields = [
        byteField('targetSize', data.targetSize),
        byteField('requestedBytes', total(data.requested)),
        byteField('verifiedBytes', total(data.verified)),
        byteField('nativeHoleBytes', total(data.nativeHoles)),
        byteField('unknownBytes', total(data.unknown)),
        byteField('unreadableBytes', total(data.unreadable)),
      ];
      model.groups = groups(
        [
          ['requested', data.requested],
          ['verified', data.verified],
          ['nativeHoles', data.nativeHoles],
          ['unknown', data.unknown],
          ['unreadable', data.unreadable],
        ],
        (value) => range(value, translate),
        translate,
      );
      break;
    }
    case 'namespace': {
      const data = coverage.value;
      model.fields = [
        ...contextFields(data.context, translate),
        field('rootId', data.rootId),
        field('querySha256', data.querySha256),
        field('orderingId', data.orderingId),
        field(
          'verifiedObjects',
          data.manifest?.verifiedObjects ??
            data.pages.filter((page) => page.verified).reduce((total, page) => total + page.objectCount, 0n),
        ),
        field('verifiedPages', data.manifest?.pageCount ?? BigInt(data.pages.filter((page) => page.verified).length)),
        field('observedPages', data.manifest?.pageCount ?? BigInt(data.pages.length)),
        field('eof', translate(`structureRun.coverage.${complete ? 'verifiedEof' : 'eofNotEstablished'}`)),
      ];
      break;
    }
    case 'keys': {
      const data = coverage.value;
      if (!data.ordering) throw new Error('Missing key ordering');
      model.fields = [
        ...contextFields(data.context, translate),
        field('comparatorId', data.ordering.comparatorId),
        field('sortKeyEncodingId', data.ordering.sortKeyEncodingId),
        field('orderingWitness', data.ordering.witnessSha256),
      ];
      model.groups = groups(
        [
          ['requested', data.requested],
          ['verified', data.verified],
          ['tombstones', data.tombstones],
          ['unknown', data.unknown],
          ['unreadable', data.unreadable],
        ],
        (value) => keyRange(value, translate),
        translate,
      );
      break;
    }
    case 'events': {
      const data = coverage.value;
      model.fields = [
        ...contextFields(data.context, translate),
        field('sequenceDomain', data.sequenceDomain),
        field('orderingId', data.nativeOrderingId),
        field('ordering', translate(`structureRun.coverage.orderings.${data.ordering}`)),
      ];
      for (const [name, value] of [
        ['eventClock', data.eventClock],
        ['observationClock', data.observationClock],
        ['receiptClock', data.receiptClock],
      ] as const) {
        if (value) model.fields.push(field(name, clock(value, translate)));
      }
      model.groups = groups(
        [
          ['requested', data.requested],
          ['verified', data.verified],
          ['nativeGaps', data.nativeGaps],
          ['unknown', data.unknown],
          ['unreadable', data.unreadable],
        ],
        (value) =>
          translate('structureRun.coverage.sequenceRange', {
            first: value.first.toString(),
            last: value.lastInclusive.toString(),
          }),
        translate,
      );
      break;
    }
    case 'runtime': {
      const data = coverage.value;
      model.fields = [
        ...contextFields(data.context, translate),
        field('snapshotId', data.snapshotId),
        field('requestedComponents', BigInt(data.requested.length)),
        field('capturedComponents', BigInt(data.captured.length)),
        field('notCapturedComponents', BigInt(data.notCaptured.length)),
        field('unavailableComponents', BigInt(data.unavailable.length)),
        field('unknownComponents', BigInt(data.unknown.length)),
      ];
      model.groups = groups(
        [
          ['requested', data.requested],
          ['captured', data.captured],
          ['notCaptured', data.notCaptured],
          ['unavailable', data.unavailable],
          ['unknown', data.unknown],
        ],
        (value) => runtime(value, translate),
        translate,
      );
      break;
    }
    case 'unresolved': {
      const selector = coverageSelectorFields(coverage.value, translate);
      model.fields = selector.fields;
      model.groups = [
        {
          label: translate('structureRun.coverage.originalSelector'),
          lines: [selector.json],
        },
      ];
      break;
    }
  }
  return model;
}
