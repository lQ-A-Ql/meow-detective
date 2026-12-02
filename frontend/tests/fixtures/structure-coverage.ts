import type { StructureCoverageContext, StructureCoverageSummary } from '@/types/structureCoverage';

export const nativeVersionText = '{"generation":18446744073709551615,"epoch":9007199254740993}';

const context: StructureCoverageContext = {
  viewId: 'coverage-projection-input',
  nativeNamespace: 'projection-values',
  version: {
    adapterId: 'coverage-projection-test',
    nativeKind: 'snapshot',
    nativeValue: nativeVersionText,
    witnessSha256: 'a'.repeat(64),
  },
};

export const coverageSummaries = {
  bytes: {
    complete: false,
    hasProvenPortion: true,
    coverage: {
      space: 'bytes',
      targetSize: '18446744073709551615',
      requestedBytes: '9007199254740993',
      verifiedBytes: '9007199254740989',
      nativeHoleBytes: '1',
      unknownBytes: '2',
      unreadableBytes: '1',
      requested: [{ start: '0', length: '9007199254740993' }],
      verified: [{ start: '0', length: '9007199254740989' }],
      nativeHoles: [{ start: '9007199254740989', length: '1' }],
      unknown: [{ start: '9007199254740990', length: '2' }],
      unreadable: [{ start: '9007199254740992', length: '1' }],
    },
  },
  namespace: {
    complete: true,
    hasProvenPortion: true,
    coverage: {
      space: 'namespace',
      context,
      rootId: 'root',
      querySha256: 'b'.repeat(64),
      orderingId: 'native-order',
      verifiedObjects: '18446744073709551615',
      verifiedPages: '1',
      observedPages: '1',
      verifiedEof: true,
      eofWitnessSha256: 'c'.repeat(64),
    },
  },
  keys: {
    complete: false,
    hasProvenPortion: true,
    coverage: {
      space: 'keys',
      context,
      comparatorId: 'native-comparator',
      sortKeyEncodingId: 'order-preserving-key',
      orderingWitnessSha256: 'd'.repeat(64),
      requested: [{ lower: { kind: 'unbounded_start' }, upper: { kind: 'unbounded_end' } }],
      verified: [
        {
          lower: { kind: 'unbounded_start' },
          upper: { kind: 'before', nativeKeyHex: '00ff', sortKeyHex: '01' },
        },
      ],
      tombstones: [
        {
          lower: { kind: 'before', nativeKeyHex: '00ff', sortKeyHex: '01' },
          upper: { kind: 'after', nativeKeyHex: '00ff', sortKeyHex: '01' },
        },
      ],
      unknown: [
        {
          lower: { kind: 'after', nativeKeyHex: '00ff', sortKeyHex: '01' },
          upper: { kind: 'before', nativeKeyHex: '80', sortKeyHex: '02' },
        },
      ],
      unreadable: [
        {
          lower: { kind: 'before', nativeKeyHex: '80', sortKeyHex: '02' },
          upper: { kind: 'unbounded_end' },
        },
      ],
    },
  },
  events: {
    complete: false,
    hasProvenPortion: true,
    coverage: {
      space: 'events',
      context,
      sequenceDomain: 'journal-sequence',
      nativeOrderingId: 'journal-order',
      ordering: 'receipt_time',
      requested: [{ first: '0', lastInclusive: '18446744073709551615' }],
      verified: [{ first: '0', lastInclusive: '9007199254740992' }],
      nativeGaps: [{ first: '9007199254740993', lastInclusive: '9007199254740993' }],
      unknown: [{ first: '9007199254740994', lastInclusive: '18446744073709551614' }],
      unreadable: [{ first: '18446744073709551615', lastInclusive: '18446744073709551615' }],
      eventClock: { kind: 'fixed_offset', seconds: '-3600', uncertaintyNanoseconds: '9007199254740993' },
      observationClock: { kind: 'timezone_unknown' },
      receiptClock: { kind: 'monotonic', clockId: 'receipt-clock', uncertaintyNanoseconds: '18446744073709551615' },
    },
  },
  runtime: {
    complete: false,
    hasProvenPortion: true,
    coverage: {
      space: 'runtime',
      context,
      snapshotId: 'runtime-snapshot',
      requestedComponents: '4',
      capturedComponents: '1',
      notCapturedComponents: '1',
      unavailableComponents: '1',
      unknownComponents: '1',
      requested: [
        { kind: 'process', processId: '18446744073709551615' },
        { kind: 'native_state', nativeKind: 'process-state', nativeId: 'not-captured' },
        { kind: 'native_state', nativeKind: 'process-state', nativeId: 'unavailable' },
        {
          kind: 'memory_region',
          processId: '18446744073709551615',
          range: { start: '9007199254740993', length: '4096' },
        },
      ],
      captured: [{ kind: 'process', processId: '18446744073709551615' }],
      notCaptured: [{ kind: 'native_state', nativeKind: 'process-state', nativeId: 'not-captured' }],
      unavailable: [{ kind: 'native_state', nativeKind: 'process-state', nativeId: 'unavailable' }],
      unknown: [
        {
          kind: 'memory_region',
          processId: '18446744073709551615',
          range: { start: '9007199254740993', length: '4096' },
        },
      ],
    },
  },
  unresolved: {
    complete: false,
    hasProvenPortion: false,
    coverage: {
      space: 'unresolved',
      selector: { kind: 'block', viewId: 'unresolved-input', range: { start: '9007199254740993', length: '4096' } },
      selectorJson: '{"kind":"block","viewId":"unresolved-input","range":{"start":9007199254740993,"length":4096}}',
    },
  },
} satisfies Record<'bytes' | 'namespace' | 'keys' | 'events' | 'runtime' | 'unresolved', StructureCoverageSummary>;
