import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { registryFiletimeUtc, registryValueRows } from '@/features/registry-browser/value-model';
import { valueMetadata } from '@/lib/api/registry-browser-codec';
import { ItemReadState, OverlaySource, ValueMetadataSchema } from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import i18n from '@/i18n';

describe('registry value presentation', () => {
  it('retains decimal FILETIME precision until conversion to a date', () => {
    expect(registryFiletimeUtc('133700000000000001')).toMatch(/Z$/);
    expect(registryFiletimeUtc('not-a-time')).toBeUndefined();
    expect(registryFiletimeUtc('1')).toBe('1601-01-01T00:00:00.000Z');
    expect(registryFiletimeUtc('116444735999999999')).toBe('1969-12-31T23:59:59.999Z');
    expect(registryFiletimeUtc('116444736000010000')).toBe('1970-01-01T00:00:00.001Z');
  });

  it('formats bigint byte lengths and preserves actual default value names', () => {
    const value = valueMetadata(
      create(ValueMetadataSchema, {
        name: '',
        typeCode: 3,
        byteLength: 18_446_744_073_709_551_615n,
        readState: ItemReadState.READABLE,
        overlaySource: OverlaySource.BASE,
        dataOverlaySource: OverlaySource.BASE,
      }),
    );
    const [row] = registryValueRows([value], i18n.t);
    expect(row.displayName).toBe(i18n.t('registryBrowser.defaultValue'));
    expect(row.displayLength.replace(/[^0-9]/g, '')).toBe('18446744073709551615');
    expect(row.byteLength).toBe(18_446_744_073_709_551_615n);
  });
});
