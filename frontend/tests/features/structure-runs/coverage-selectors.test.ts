import { describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { coverageSummaryModel } from '@/features/structure-runs/coverage-summary';
import type { StructureCoverageSelector } from '@/types/structureCoverage';
import { coverageSummaries, nativeVersionText } from '../../fixtures/structure-coverage';

const t = i18n.getFixedT('en');
const boundary = coverageSummaries.namespace.coverage.context.version;

function fields(selector: StructureCoverageSelector) {
  return coverageSummaryModel(
    {
      complete: false,
      hasProvenPortion: false,
      coverage: { space: 'unresolved', selector, selectorJson: '{"scope":"selector display input"}' },
    },
    t,
  ).fields;
}

describe('coverage selector display boundaries', () => {
  it('keeps named file streams and object ranges at their exact byte addresses', () => {
    const range = { start: '18446744073709547519', length: '4096' };
    const file = fields({
      kind: 'file',
      viewId: 'view',
      namespaceSnapshot: nativeVersionText,
      fileEntryId: 'file',
      stream: 'named-stream',
      range,
    });
    expect(file).toContainEqual({ label: 'Data stream', text: 'named-stream' });
    expect(file).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Offset 18446744073709547519, length 4096 bytes',
    });
    const object = fields({
      kind: 'object',
      viewId: 'view',
      nativeNamespace: 'objects',
      objectId: 'object',
      objectVersion: nativeVersionText,
      range,
    });
    expect(object).toContainEqual({ label: 'Object version', text: nativeVersionText });
    expect(object).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Offset 18446744073709547519, length 4096 bytes',
    });
  });

  it('preserves inclusive and exclusive native key boundaries and the comparator identity', () => {
    const interval = fields({
      kind: 'key',
      viewId: 'view',
      nativeNamespace: 'keys',
      boundary,
      range: {
        kind: 'interval',
        lowerKeyHex: '',
        lowerInclusive: true,
        upperKeyHex: '00ff',
        upperInclusive: false,
        ordering: 'native',
        comparatorId: 'native-comparator',
      },
    });
    expect(interval).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Empty key (inclusive) to 00ff (exclusive), comparator native-comparator',
    });
    const unbounded = fields({
      kind: 'key',
      viewId: 'view',
      nativeNamespace: 'keys',
      boundary,
      range: { kind: 'interval', upperKeyHex: '80', upperInclusive: true, ordering: 'bytewise' },
    });
    expect(unbounded).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Unbounded start to 80 (inclusive), comparator Bytewise',
    });
    const exact = fields({
      kind: 'key',
      viewId: 'view',
      nativeNamespace: 'keys',
      boundary,
      range: { kind: 'exact', keyHex: '' },
    });
    expect(exact).toContainEqual({ label: 'Unresolved requested scope', text: 'Native key Empty key' });
  });

  it('preserves event time JSON and explicitly unbounded sequence endpoints', () => {
    const timeJson = '{"clock":"reception","startUnixMs":-9223372036854775808,"endUnixMs":9223372036854775807}';
    const event = fields({
      kind: 'event',
      viewId: 'view',
      sequenceDomain: 'journal',
      boundary,
      ordering: 'reception_time',
      timeJson,
    });
    expect(event).toContainEqual({ label: 'Requested time range', text: timeJson });
    expect(event).toContainEqual({ label: 'Ordering', text: 'Reception time' });
    expect(event).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Sequence Unbounded start to Unbounded end (inclusive)',
    });
  });

  it('keeps process and region snapshot scopes independent of component totals', () => {
    const process = fields({
      kind: 'runtime',
      viewId: 'view',
      snapshotId: 'snapshot',
      stateKind: 'memory',
      scope: { kind: 'process', processId: '18446744073709551615' },
    });
    expect(process).toContainEqual({ label: 'Process identity', text: '18446744073709551615' });
    expect(process).toContainEqual({ label: 'Requested snapshot scope', text: 'Process' });
    const region = fields({
      kind: 'runtime',
      viewId: 'view',
      snapshotId: 'snapshot',
      stateKind: 'memory',
      scope: {
        kind: 'region',
        processId: '18446744073709551615',
        regionId: 'region',
        range: { start: '9007199254740993', length: '4096' },
      },
    });
    expect(region).toContainEqual({ label: 'Requested snapshot scope', text: 'Memory region' });
    expect(region).toContainEqual({ label: 'Region identity', text: 'region' });
    expect(region).toContainEqual({
      label: 'Unresolved requested scope',
      text: 'Offset 9007199254740993, length 4096 bytes',
    });
    for (const value of [process, region]) {
      expect(value.some((field) => field.label === 'Requested components')).toBe(false);
    }
  });
});
