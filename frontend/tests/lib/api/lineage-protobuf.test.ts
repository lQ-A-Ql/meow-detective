import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { EntrySchema, LineagePageSchema, ReadLineageResponseSchema } from '@/gen/proto/meow/lineage/v1/lineage_pb';
import { NativeVersionSchema } from '@/gen/proto/meow/structure/operations/v1/operations_pb';
import { entry, page, reference } from '@/lib/api/lineage-codec';
import { lineagePage, lineageSelection } from '../../fixtures/evidence-lineage';
import { projectLineagePage } from '@/features/structure-runs/lineage-page';

function file(sourceId: string, revision = 18_446_744_073_709_551_615n, generation = 'catalog') {
  return create(EvidenceRefSchema, {
    target: {
      case: 'file',
      value: {
        generation: {
          sourceRevision: { caseId: 'case', sourceId, revision },
          generation,
        },
        fileEntryId: '42',
      },
    },
  });
}

describe('structured lineage protocol', () => {
  it('keeps same-number records from separate sources and generations distinct', () => {
    const original = reference(file('source-a'));
    const otherSource = reference(file('source-b'));
    const otherRevision = reference(file('source-a', 9_007_199_254_740_993n));
    const otherGeneration = reference(file('source-a', 18_446_744_073_709_551_615n, 'next'));
    expect(original.revision).toBe(18_446_744_073_709_551_615n);
    expect(original.localId).toBe('42');
    expect(new Set([original.key, otherSource.key, otherRevision.key, otherGeneration.key]).size).toBe(4);
    expect(original.reference.target.case).toBe('file');
  });

  it('round-trips typed fact identities, native versions, inputs and byte scopes without JSON fields', () => {
    const input = file('source-a');
    const native = create(NativeVersionSchema, {
      version: {
        case: 'btrfs',
        value: {
          fsid: 'filesystem',
          generation: 18_446_744_073_709_551_615n,
          deviceCount: 9_007_199_254_740_993n,
          mappingSha256: 'a'.repeat(64),
        },
      },
    });
    const response = create(ReadLineageResponseSchema, {
      result: {
        case: 'value',
        value: {
          subject: input,
          highWater: 18_446_744_073_709_551_615n,
          nodesVisited: 9_007_199_254_740_993n,
          entries: [
            {
              entry: {
                case: 'fact',
                value: {
                  identity: { caseId: 'case', logicalKey: 'proof', versionId: 'version' },
                  contentSha256: 'b'.repeat(64),
                  ledgerSequence: 9_007_199_254_740_993n,
                  summary: {
                    subject: input,
                    nativeVersions: [native],
                    fixedInputs: [input],
                    scope: {
                      space: 'bytes',
                      targetSize: 18_446_744_073_709_551_615n,
                      ranges: [{ start: 9_007_199_254_740_993n, length: 4096n }],
                    },
                  },
                },
              },
            },
          ],
        },
      },
    });
    const decoded = fromBinary(ReadLineageResponseSchema, toBinary(ReadLineageResponseSchema, response));
    if (decoded.result.case !== 'value') throw new Error('lineage page required');
    const projected = page(decoded.result.value);
    expect(projected.highWater).toBe(18_446_744_073_709_551_615n);
    const fact = projected.entries[0];
    if (fact.kind !== 'fact') throw new Error('fact required');
    expect(fact.identity.versionId).toBe('version');
    expect(fact.ledgerSequence).toBe(9_007_199_254_740_993n);
    expect(fact.summary.scope.ranges[0].start).toBe(9_007_199_254_740_993n);
    expect(fact.summary.nativeVersions[0]).toEqual(native);
    expect(fact.summary.fixedInputs).toEqual([input]);
    expect(fact).not.toHaveProperty('identityJson');
    expect(fact).not.toHaveProperty('definitionJson');
  });

  it('compares complete subjects while projecting a native binary page', () => {
    const original = file('source-a');
    const binary = create(LineagePageSchema, {
      subject: original,
      highWater: 9_007_199_254_740_993n,
      nodesVisited: 1n,
      manifestSha256: 'c'.repeat(64),
    });
    const projected = page(fromBinary(LineagePageSchema, toBinary(LineagePageSchema, binary)));
    const selection = { ...lineageSelection, subject: original };
    expect(projectLineagePage(selection, {}, projected).subject).toEqual(original);
    for (const subject of [
      file('source-b'),
      file('source-a', 2n),
      file('source-a', 18_446_744_073_709_551_615n, 'next'),
    ]) {
      expect(() => projectLineagePage({ ...selection, subject }, {}, projected)).toThrow();
    }
  });

  it('requires typed assertion identities and full execution receipts', () => {
    expect(() =>
      entry(
        create(EntrySchema, {
          entry: { case: 'fact', value: {} },
        }),
      ),
    ).toThrow('Missing lineage assertion identity');
    expect(() =>
      entry(
        create(EntrySchema, {
          entry: { case: 'execution', value: { summary: { linkId: 'execution' } } },
        }),
      ),
    ).toThrow('Missing execution receipt');
    expect(projectLineagePage(lineageSelection, {}, lineagePage([])).entries).toEqual([]);
  });
});
