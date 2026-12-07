import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { TargetSelectorSchema } from '@/gen/proto/meow/structure/selectors/v1/selector_pb';
import { coverageSelectorFields } from '@/features/structure-runs/coverage-selector-fields';

describe('generated coverage selectors', () => {
  it('retains named streams and full-width ranges without converting to number', () => {
    const selector = create(TargetSelectorSchema, {
      target: {
        case: 'file',
        value: {
          viewId: 'view',
          namespaceSnapshot: 'snapshot',
          fileEntryId: 'file',
          stream: 'named-stream',
          range: { start: 18446744073709547519n, length: 4096n },
        },
      },
    });
    const result = coverageSelectorFields(selector, i18n.getFixedT('en'));
    expect(result.fields.some((field) => field.text === 'named-stream')).toBe(true);
    expect(result.fields.some((field) => field.text === 'Offset 18446744073709547519, length 4096 bytes')).toBe(true);
    expect(result.json).toContain('"18446744073709547519"');
  });
});
