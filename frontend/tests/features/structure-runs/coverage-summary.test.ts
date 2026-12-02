import { describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { coverageSummaryModel } from '@/features/structure-runs/coverage-summary';
import type { StructureCoverageSelector, StructureCoverageSummary } from '@/types/structureCoverage';
import { coverageSummaries, nativeVersionText } from '../../fixtures/structure-coverage';

const t = i18n.getFixedT('en');

describe('coverage summary display model', () => {
  it('keeps exact byte totals and ranges beyond the JavaScript integer boundary', () => {
    const before = JSON.stringify(coverageSummaries.bytes);
    const model = coverageSummaryModel(coverageSummaries.bytes, t);
    const field = (name: string) =>
      model.fields.find((field) => field.label === t(`structureRun.coverage.${name}`))?.text;
    expect(field('targetSize')).toBe('18446744073709551615 bytes');
    expect(field('requestedBytes')).toBe('9007199254740993 bytes');
    expect(field('verifiedBytes')).toBe('9007199254740989 bytes');
    expect(field('nativeHoleBytes')).toBe('1 bytes');
    expect(field('unknownBytes')).toBe('2 bytes');
    expect(field('unreadableBytes')).toBe('1 bytes');
    expect(model.groups[4].lines).toEqual(['Offset 9007199254740992, length 1 bytes']);
    expect(model.completion).toBe(t('structureRun.coverage.incomplete'));
    expect(JSON.stringify(coverageSummaries.bytes)).toBe(before);
  });

  it('distinguishes verified EOF from a valid continuation and preserves native version JSON', () => {
    const complete = coverageSummaryModel(coverageSummaries.namespace, t);
    expect(complete.fields).toContainEqual({ label: 'Verified objects', text: '18446744073709551615' });
    expect(complete.fields).toContainEqual({ label: 'Namespace end', text: 'Verified EOF' });
    expect(complete.fields).toContainEqual({ label: 'Native version', text: nativeVersionText });
    const { eofWitnessSha256: _eof, ...coverage } = coverageSummaries.namespace.coverage;
    const partial = coverageSummaryModel(
      {
        complete: false,
        hasProvenPortion: true,
        coverage: { ...coverage, verifiedEof: false, nextCursor: 'next-page' },
      },
      t,
    );
    expect(partial.fields).toContainEqual({ label: 'Namespace end', text: 'EOF not established' });
    expect(partial.fields).toContainEqual({ label: 'Continuation', text: 'next-page' });
    expect(partial.fields.some((field) => field.label === 'EOF witness')).toBe(false);
    expect(partial.fields.some((field) => field.label === 'Target size')).toBe(false);
  });

  it('displays key boundaries and event sequence intervals without object cardinalities', () => {
    const keys = coverageSummaryModel(coverageSummaries.keys, t);
    expect(keys.fields).toContainEqual({ label: 'Key comparator', text: 'native-comparator' });
    expect(keys.groups[2].lines).toEqual([
      'Before native key 00ff (sort key 01) to After native key 00ff (sort key 01)',
    ]);
    const events = coverageSummaryModel(coverageSummaries.events, t);
    expect(events.groups[0].lines).toEqual(['Sequence 0 to 18446744073709551615 (inclusive)']);
    expect(events.groups[2].lines).toEqual(['Sequence 9007199254740993 to 9007199254740993 (inclusive)']);
    expect(events.fields).toContainEqual({
      label: 'Receipt clock',
      text: 'Monotonic clock receipt-clock, uncertainty 18446744073709551615 ns',
    });
    for (const model of [keys, events]) {
      expect(model.fields.some((field) => ['Verified objects', 'Target size'].includes(field.label))).toBe(false);
    }
  });

  it('keeps runtime classes and unknown memory ranges separate', () => {
    const model = coverageSummaryModel(coverageSummaries.runtime, t);
    expect(model.fields).toContainEqual({ label: 'Requested components', text: '4' });
    for (const label of [
      'Captured components',
      'Not captured components',
      'Unavailable components',
      'Unknown components',
    ]) {
      expect(model.fields).toContainEqual({ label, text: '1' });
    }
    expect(model.groups[4].lines).toEqual([
      'Process 18446744073709551615, memory region Offset 9007199254740993, length 4096 bytes',
    ]);
  });

  it('retains the unresolved selector and exact requested gap', () => {
    const model = coverageSummaryModel(coverageSummaries.unresolved, t);
    expect(model.completion).toBe('Coverage not established');
    expect(model.fields).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Offset 9007199254740993, length 4096 bytes',
    });
    expect(model.groups[0].lines).toEqual([coverageSummaries.unresolved.coverage.selectorJson]);
    expect(model.fields.some((field) => field.label === 'Target size')).toBe(false);
  });

  it('projects all unresolved selector kinds using their declared scope', () => {
    const boundary = coverageSummaries.namespace.coverage.context.version;
    const selectors: StructureCoverageSelector[] = [
      { kind: 'file', viewId: 'view', namespaceSnapshot: nativeVersionText, fileEntryId: 'file' },
      {
        kind: 'object',
        viewId: 'view',
        nativeNamespace: 'objects',
        objectId: 'object',
        objectVersion: nativeVersionText,
      },
      { kind: 'key', viewId: 'view', nativeNamespace: 'keys', range: { kind: 'all' }, boundary },
      {
        kind: 'namespace',
        viewId: 'view',
        namespaceSnapshot: nativeVersionText,
        rootId: 'root',
        queryJson: '{"pageSize":512}',
      },
      {
        kind: 'event',
        viewId: 'view',
        sequenceDomain: 'journal',
        boundary,
        first: '9007199254740993',
        lastInclusive: '18446744073709551615',
        ordering: 'native_sequence',
      },
      { kind: 'runtime', viewId: 'view', snapshotId: 'snapshot', stateKind: 'memory', scope: { kind: 'snapshot' } },
    ];
    const models = selectors.map((selector) =>
      coverageSummaryModel(
        {
          complete: false,
          hasProvenPortion: false,
          coverage: { space: 'unresolved', selector, selectorJson: '{"scope":"unit display input"}' },
        },
        t,
      ),
    );
    expect(models[0].fields).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Entire file; byte total not established',
    });
    expect(models[1].fields).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Entire object; byte total not established',
    });
    expect(models[2].fields).toContainEqual({ label: 'Unresolved requested scope', text: 'All keys' });
    expect(models[3].fields).toContainEqual({ label: 'Requested query', text: '{"pageSize":512}' });
    expect(models[4].fields).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Sequence 9007199254740993 to 18446744073709551615 (inclusive)',
    });
    expect(models[5].fields).toContainEqual({ label: 'Requested snapshot scope', text: 'Entire snapshot' });
  });

  it('uses the centralized translations in both languages for every coverage space', () => {
    for (const language of ['en', 'zh-CN']) {
      const translate = i18n.getFixedT(language);
      for (const summary of Object.values(coverageSummaries) as StructureCoverageSummary[]) {
        const model = coverageSummaryModel(summary, translate);
        expect(model.title).toBe(translate(`structureRun.coverage.spaces.${summary.coverage.space}`));
        expect(JSON.stringify(model)).not.toContain('structureRun.coverage.');
      }
    }
  });
});
