import { create } from '@bufbuild/protobuf';
import { TargetCoverageSchema } from '@/gen/proto/meow/structure/coverage/v1/coverage_pb';

export const nativeVersionText = '{"generation":18446744073709551615,"epoch":9007199254740993}';
const context = {
  viewId: 'view',
  nativeNamespace: 'namespace',
  version: {
    adapterId: 'native',
    nativeKind: 'snapshot',
    nativeValue: nativeVersionText,
    witnessSha256: 'a'.repeat(64),
  },
};
export const coverageSummaries = {
  bytes: create(TargetCoverageSchema, {
    coverage: {
      case: 'bytes',
      value: {
        targetSize: 18446744073709551615n,
        requested: [{ start: 0n, length: 9007199254740993n }],
        verified: [{ start: 0n, length: 9007199254740989n }],
        nativeHoles: [{ start: 9007199254740989n, length: 1n }],
        unknown: [{ start: 9007199254740990n, length: 2n }],
        unreadable: [{ start: 9007199254740992n, length: 1n }],
      },
    },
  }),
  namespace: create(TargetCoverageSchema, {
    coverage: {
      case: 'namespace',
      value: {
        context,
        rootId: 'root',
        querySha256: 'b'.repeat(64),
        orderingId: 'native-order',
        manifest: {
          pageCount: 1n,
          verifiedObjects: 18446744073709551615n,
          lastPageSha256: 'c'.repeat(64),
          lastReceiptId: 'receipt',
          eofWitnessSha256: 'd'.repeat(64),
          manifestSha256: 'e'.repeat(64),
        },
      },
    },
  }),
  keys: create(TargetCoverageSchema, {
    coverage: {
      case: 'keys',
      value: {
        context,
        ordering: { comparatorId: 'native-comparator', sortKeyEncodingId: 'encoding', witnessSha256: 'a'.repeat(64) },
        requested: [
          {
            lower: { boundary: { case: 'unboundedStart', value: {} } },
            upper: { boundary: { case: 'unboundedEnd', value: {} } },
          },
        ],
        unknown: [
          {
            lower: { boundary: { case: 'unboundedStart', value: {} } },
            upper: { boundary: { case: 'unboundedEnd', value: {} } },
          },
        ],
      },
    },
  }),
  events: create(TargetCoverageSchema, {
    coverage: {
      case: 'events',
      value: {
        context,
        sequenceDomain: 'journal',
        nativeOrderingId: 'journal-order',
        ordering: 'receipt_time',
        requested: [{ first: 0n, lastInclusive: 18446744073709551615n }],
        unknown: [{ first: 0n, lastInclusive: 18446744073709551615n }],
        eventClock: { basis: { case: 'fixedOffsetSeconds', value: -3600 }, uncertaintyNanoseconds: 9007199254740993n },
        receiptClock: { basis: { case: 'monotonicClockId', value: 'receipt-clock' } },
      },
    },
  }),
  runtime: create(TargetCoverageSchema, {
    coverage: {
      case: 'runtime',
      value: {
        context,
        snapshotId: 'runtime',
        requested: [{ component: { case: 'processId', value: '18446744073709551615' } }],
        unknown: [{ component: { case: 'processId', value: '18446744073709551615' } }],
      },
    },
  }),
  unresolved: create(TargetCoverageSchema, {
    coverage: {
      case: 'unresolved',
      value: {
        target: { case: 'block', value: { viewId: 'unresolved', range: { start: 9007199254740993n, length: 4096n } } },
      },
    },
  }),
};
