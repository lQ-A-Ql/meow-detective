import { describe, expect, it } from 'vitest';
import { registryTreeNodes, flattenRegistryTree, filterRegistryTree } from '@/features/registry-browser/tree-model';
import { registryFileReference, registrySession } from '../../fixtures/registry-browser';

describe('registry tree evidence selection', () => {
  it('binds the active root to the complete file reference', () => {
    const session = registrySession();
    const replacedHive = { ...session.hive, fileRef: registryFileReference('source', 'catalog-replaced') };
    const nodes = registryTreeNodes([replacedHive], session, {}, new Set(['root']), new Set(), {}, 'browser');
    expect(nodes[0].key).toBeUndefined();
    expect(nodes[0].expanded).toBe(false);
  });

  it('preserves active root metadata and filters only loaded keys', () => {
    const session = registrySession();
    const nodes = registryTreeNodes([session.hive], session, {}, new Set(['root']), new Set(), {}, 'browser');
    expect(nodes[0].key).toEqual(session.rootKey);
    expect(nodes[0].expanded).toBe(true);
    expect(flattenRegistryTree(nodes)).toHaveLength(1);
    expect(filterRegistryTree(nodes, 'SOFTWARE')).toHaveLength(1);
    expect(filterRegistryTree(nodes, 'unloaded')).toHaveLength(0);
  });
});
