import type { RegistryValueMetadata } from '@/types/registryBrowser';
import type { RegistryValueRow } from './types';
type Translate = (key: string, options?: Record<string, unknown>) => string;

export function registryValueRows(values: RegistryValueMetadata[], t: Translate): RegistryValueRow[] {
  return values.map((value) => ({
    ...value,
    displayName: value.name === '' ? t('registryBrowser.defaultValue') : value.name,
    displayPreview:
      value.readState === 'corrupt'
        ? t('registryBrowser.unreadableValue')
        : value.typeCode === 3 || value.readState === 'unsupported'
          ? t('registryBrowser.binaryBytes', { count: value.byteLength.toString() })
          : value.preview ||
            ([1, 2, 6, 7].includes(value.typeCode)
              ? t('registryBrowser.emptyString')
              : t('registryBrowser.binaryBytes', { count: value.byteLength.toString() })),
    displayLength: value.byteLength.toLocaleString(),
  }));
}
export function registryFiletimeUtc(filetime?: string): string | undefined {
  if (!filetime || !/^\d+$/.test(filetime)) return undefined;
  const milliseconds = BigInt(filetime) / 10000n - 11644473600000n;
  if (milliseconds < -8640000000000000n || milliseconds > 8640000000000000n) return undefined;
  return new Date(Number(milliseconds)).toISOString();
}
