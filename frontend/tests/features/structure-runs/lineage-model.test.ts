import { describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { lineageRows } from '@/features/structure-runs/lineage-model';
import { lineageEntries, lineageScope, sourceReference } from '../../fixtures/evidence-lineage';
import { nativeVersionText } from '../../fixtures/structure-coverage';

const t = i18n.getFixedT('en');

describe('source relation display projection', () => {
  it('keeps exact revisions, byte ranges and native text while excluding every opaque body', () => {
    const rows = lineageRows(lineageEntries, lineageScope, t);
    expect(rows[0].fields).toContainEqual({ label: 'Source revision', text: '18446744073709551615' });
    expect(rows[1].fields).toContainEqual({ label: 'Byte range', text: 'Offset 9007199254740993, length 4096 bytes' });
    expect(rows[1].groups[0].lines).toEqual([nativeVersionText]);
    expect(JSON.stringify(rows)).not.toContain('private-host');
    expect(JSON.stringify(rows)).not.toContain('secret');
  });

  it('retains confidence independently from verification and current availability', () => {
    const fact = lineageEntries[1];
    if (fact.kind !== 'fact') throw new Error('fact required');
    for (const confidence of ['candidate', 'corroborated', 'proven', 'conflicted'] as const) {
      const rows = lineageRows(
        [{ ...fact, summary: { ...fact.summary, confidence } }, lineageEntries[3]],
        lineageScope,
        t,
      );
      expect(rows[0].badge?.text).toBe(t(`structureRun.lineage.confidence.${confidence}`));
      expect(rows[1].fields).toContainEqual({ label: 'Verification kind', text: 'Byte coverage' });
    }
    const node = lineageEntries[0];
    if (node.kind !== 'node') throw new Error('node required');
    const rows = lineageRows(
      [
        {
          ...node,
          summary: {
            reference: sourceReference,
            availability: {
              status: 'unavailable',
              gaps: [{ subject: sourceReference, reason: 'source_deleted' }],
            },
          },
        },
        fact,
      ],
      lineageScope,
      t,
    );
    expect(rows[0].fields).toContainEqual({ label: 'Current availability', text: 'Unavailable' });
    expect(rows[0].groups[0].lines).toContain('Source deleted');
    expect(rows[1].badge?.text).toBe('Corroborated');
  });

  it.each([
    ['native_version_changed', 'Native object version changed', '原生对象版本已经改变'],
    ['parser_changed', 'Parser version changed', '解析器版本已经改变'],
    ['policy_changed', 'Processing policy version changed', '处理策略版本已经改变'],
  ] as const)('renders the current availability reason %s in both languages', (reason, english, chinese) => {
    const node = lineageEntries[0];
    if (node.kind !== 'node') throw new Error('node required');
    const unavailable = {
      ...node,
      summary: {
        reference: sourceReference,
        availability: {
          status: 'unavailable' as const,
          gaps: [{ subject: sourceReference, reason }],
        },
      },
    };
    for (const [language, expected] of [
      ['en', english],
      ['zh-CN', chinese],
    ] as const) {
      const rows = lineageRows([unavailable], lineageScope, i18n.getFixedT(language));
      expect(rows[0].groups[0].lines).toContain(expected);
    }
  });

  it('retains a joint recovery group and the exact selected replica instead of counting sufficient helpers', () => {
    const support = lineageEntries[2];
    if (support.kind !== 'support' || !support.summary.group) throw new Error('group required');
    const rows = lineageRows([support], lineageScope, t);
    expect(rows[0].groups[0].title).toBe('Joint native recovery group');
    expect(rows[0].groups[0].lines).toContain('Support group identity: joint-group');
    expect(rows[0].fields).toContainEqual({ label: 'Member role', text: 'parity' });
    expect(rows[0].fields).toContainEqual({ label: 'Native member slot', text: '0' });
    const replica = lineageRows(
      [
        {
          ...support,
          summary: {
            ...support.summary,
            required: false,
            group: {
              ...support.summary.group,
              semantics: {
                kind: 'selected_replica',
                selected: sourceReference,
                selectionWitnessSha256: 'e'.repeat(64),
              },
            },
          },
        },
      ],
      lineageScope,
      t,
    )[0];
    expect(replica.groups[0].title).toBe('Selected replica');
    expect(replica.groups[0].lines).toContain('Source revision: 18446744073709551615');
    expect(replica.fields).toContainEqual({ label: 'Required input', text: 'Other supporting evidence' });
  });

  it('rejects another active case and unsupported confidence vocabulary', () => {
    expect(() => lineageRows(lineageEntries, { ...lineageScope, caseId: 'another-case' }, t)).toThrow();
    const fact = lineageEntries[1];
    if (fact.kind !== 'fact') throw new Error('fact required');
    expect(() =>
      lineageRows(
        [
          {
            ...fact,
            summary: {
              ...fact.summary,
              confidence: 'inferred-success' as typeof fact.summary.confidence,
            },
          },
        ],
        lineageScope,
        t,
      ),
    ).toThrow();
  });
});
