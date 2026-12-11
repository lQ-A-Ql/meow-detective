import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { analysisSourceContextKey, AnalysisSourceEpoch } from '@/features/analysis/types';
import { ReceiptKind, ReceiptRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { analysisResultQueryKey } from '@/features/analysis/hooks/types';

function source(receipt: string, revision: bigint) {
  return {
    id: 'source',
    platform: 'linux' as const,
    result: create(ReceiptRefSchema, {
      kind: ReceiptKind.SNAPSHOT_ANALYSIS,
      id: receipt,
      generation: {
        generation: 'immutable-catalog',
        sourceRevision: { caseId: 'case', sourceId: 'source', revision },
      },
    }),
  };
}

describe('published analysis context', () => {
  it('invalidates pending continuations when the published receipt changes', () => {
    const first = analysisSourceContextKey('case', source('first', 1n));
    const epoch = new AnalysisSourceEpoch(first);
    const operation = epoch.begin(first)!;
    const next = analysisSourceContextKey('case', source('next', 1n));
    expect(epoch.sync(next)).toBe(true);
    expect(epoch.isCurrent(operation)).toBe(false);
    expect(epoch.isBusy).toBe(false);
  });

  it('preserves exact source revision identities beyond number precision', () => {
    const first = analysisSourceContextKey('case', source('receipt', 9_007_199_254_740_992n));
    const next = analysisSourceContextKey('case', source('receipt', 9_007_199_254_740_993n));
    expect(first).not.toBe(next);
    expect(next).toContain('9007199254740993');
    expect(analysisResultQueryKey(source('receipt', 9_007_199_254_740_993n).result)).toEqual([
      '9007199254740993',
      'immutable-catalog',
      'receipt',
    ]);
  });
});
