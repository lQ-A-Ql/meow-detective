import { afterEach, describe, expect, it, vi } from 'vitest';
import { defaultSettings, parseResourceProfile, readLocalSettings, writeLocalSettings } from '@/lib/settings';

afterEach(() => vi.unstubAllGlobals());

function storage(value: unknown) {
  return { getItem: () => JSON.stringify(value), setItem: vi.fn() };
}

describe('resource profile settings', () => {
  it('loads standard for legacy settings and preserves explicit next-start selection', () => {
    vi.stubGlobal('localStorage', storage({ caseRoot: 'D:/cases' }));
    expect(readLocalSettings().resourceProfile).toBe('standard');
    expect(writeLocalSettings({ ...defaultSettings, resourceProfile: 'workstation' }).resourceProfile).toBe(
      'workstation',
    );
  });

  it('rejects unknown explicit profiles instead of silently selecting standard', () => {
    vi.stubGlobal('localStorage', storage({ resourceProfile: 'future-mode' }));
    expect(() => readLocalSettings()).toThrow('Resource profile is invalid');
    expect(() => parseResourceProfile(null)).toThrow('Resource profile is invalid');
  });
});
