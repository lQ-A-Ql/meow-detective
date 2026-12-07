import { describe, expect, it } from 'vitest';
import { toBinary } from '@bufbuild/protobuf';
import i18n from '@/i18n';
import { TargetCoverageSchema } from '@/gen/proto/meow/structure/coverage/v1/coverage_pb';
import { coverageSummaryModel } from '@/features/structure-runs/coverage-summary';
import { coverageSummaries, nativeVersionText } from '../../fixtures/structure-coverage';
const t = i18n.getFixedT('en');

describe('generated coverage display', () => {
  it('keeps exact integer counts and leaves the generated message unchanged', () => {
    const before = toBinary(TargetCoverageSchema, coverageSummaries.bytes);
    const model = coverageSummaryModel(coverageSummaries.bytes, false, t);
    expect(model.fields.find((field) => field.label === 'Target size')?.text).toBe('18446744073709551615 bytes');
    expect(model.fields.find((field) => field.label === 'Requested bytes')?.text).toBe('9007199254740993 bytes');
    expect(model.groups[4].lines).toEqual(['Offset 9007199254740992, length 1 bytes']);
    expect(toBinary(TargetCoverageSchema, coverageSummaries.bytes)).toEqual(before);
  });

  it('preserves native boundaries, intervals and explicit completion', () => {
    const namespace = coverageSummaryModel(coverageSummaries.namespace, true, t);
    expect(namespace.fields).toContainEqual({ label: 'Verified objects', text: '18446744073709551615' });
    expect(namespace.fields).toContainEqual({ label: 'Native version', text: nativeVersionText });
    expect(namespace.fields).toContainEqual({ label: 'Namespace end', text: 'Verified EOF' });
    const events = coverageSummaryModel(coverageSummaries.events, false, t);
    expect(events.groups[0].lines).toEqual(['Sequence 0 to 18446744073709551615 (inclusive)']);
    for (const coverage of Object.values(coverageSummaries)) {
      for (const language of ['en', 'zh-CN']) {
        const result = coverageSummaryModel(coverage, false, i18n.getFixedT(language));
        expect(result.title).not.toContain('structureRun.');
        expect(JSON.stringify(result)).not.toContain('$typeName');
      }
    }
  });
});
