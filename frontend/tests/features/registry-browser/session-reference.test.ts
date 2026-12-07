import { describe, expect, it } from 'vitest';
import { registryFileBelongsToContext, registrySessionMatches } from '@/features/registry-browser/session-reference';
import { registryFileReference, registrySession } from '../../fixtures/registry-browser';

const session = registrySession();
const context = {
  caseId: 'case',
  dataSourceId: 'source',
  sourceRevision: session.source.sourceRevision,
  catalogGeneration: 'catalog',
};

describe('registry session evidence reference', () => {
  it('accepts only the returned reference that identifies the requested catalog entry', () => {
    expect(registrySessionMatches(session, session.fileRef, context, 'base')).toBe(true);
    expect(registryFileBelongsToContext(session.fileRef, context)).toBe(true);
  });

  it('rejects the same local file ID from a different source or revision', () => {
    for (const fileRef of [registryFileReference('other-source'), registryFileReference('source', 'catalog', 8n)]) {
      expect(registryFileBelongsToContext(fileRef, context)).toBe(false);
      expect(registrySessionMatches({ ...session, fileRef }, session.fileRef, context, 'base')).toBe(false);
      expect(
        registrySessionMatches({ ...session, hive: { ...session.hive, fileRef } }, session.fileRef, context, 'base'),
      ).toBe(false);
    }
  });

  it('compares the complete returned catalog reference against the explicitly selected reference', () => {
    const fileRef = registryFileReference('source', 'catalog-replaced');
    expect(registryFileBelongsToContext(fileRef, context)).toBe(true);
    expect(registrySessionMatches(session, fileRef, context, 'base')).toBe(false);
    const refreshed = { ...session, fileRef, hive: { ...session.hive, fileRef } };
    expect(registrySessionMatches(refreshed, fileRef, context, 'base')).toBe(true);
  });

  it('checks the source identity, view and input fingerprint independently', () => {
    expect(registrySessionMatches(session, session.fileRef, context, 'recovered')).toBe(false);
    for (const source of [
      { ...session.source, caseId: 'other-case' },
      { ...session.source, sourceRevision: { ...session.source.sourceRevision, revision: 8n } },
      { ...session.source, inputFingerprint: '' },
    ]) {
      expect(registrySessionMatches({ ...session, source }, session.fileRef, context, 'base')).toBe(false);
    }
  });
});
