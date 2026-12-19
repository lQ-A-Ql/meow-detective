import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  defaultSettings,
  getPreviewSettings,
  parseResourceProfile,
  readLocalSettings,
  writeLocalSettings,
} from '@/lib/settings';

afterEach(() => vi.unstubAllGlobals());

function storage(value: unknown) {
  return { getItem: () => JSON.stringify(value), setItem: vi.fn() };
}

describe('resource profile settings', () => {
  it('does not persist the backend resource profile in browser settings', () => {
    const local = storage({ caseRoot: 'D:/cases', resourceProfile: 'workstation' });
    vi.stubGlobal('localStorage', local);
    const saved = writeLocalSettings(readLocalSettings());
    expect(saved).not.toHaveProperty('resourceProfile');
    expect(local.setItem).toHaveBeenCalledWith(expect.any(String), JSON.stringify(saved));
  });

  it('keeps paths and preview settings readable when the cache has an unknown old profile', () => {
    vi.stubGlobal('localStorage', storage({ caseRoot: 'D:/cases', resourceProfile: 'future-mode' }));
    expect(readLocalSettings().caseRoot).toBe('D:/cases');
    expect(getPreviewSettings().hexChunkBytes).toBe(Number(defaultSettings.hexChunkBytes));
    expect(() => parseResourceProfile('future-mode')).toThrow('Resource profile is invalid');
    expect(() => parseResourceProfile(null)).toThrow('Resource profile is invalid');
  });
});
