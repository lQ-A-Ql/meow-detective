import { describe, expect, it } from 'vitest';
import { evidenceRecordId } from '@/lib/evidence-reference';
import { createRegistryBrowserMock } from '../../../mocks/registry-browser/client';
import { sourceRevision } from '../../../mocks/registry-browser/fixtures';

describe('registry browser mock EvidenceRef contract', () => {
  it('opens the selected descriptor using its original file reference', async () => {
    const client = createRegistryBrowserMock();
    const page = await client.listHives({ caseId: sourceRevision.caseId, source: sourceRevision, limit: 20 });
    const software = page.hives.find((hive) => hive.name === 'SOFTWARE')!;
    const session = await client.openHive({ caseId: sourceRevision.caseId, fileRef: software.fileRef, view: 'base' });

    expect(session.fileRef).toBe(software.fileRef);
    expect(session.source.fileId).toBe(evidenceRecordId(software.fileRef));
    expect(session.diagnostics[0]?.itemId).toBe(session.source.fileId);
    expect(session.rootKey.keyId).toBeTruthy();
    await expect(client.closeHive({ caseId: sourceRevision.caseId, sessionId: session.sessionId })).resolves.toBe(true);
  });
});
