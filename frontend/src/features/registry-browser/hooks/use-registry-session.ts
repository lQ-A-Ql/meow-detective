import { useCallback, useEffect, useRef, useState } from 'react';
import type { RegistryBrowserClient } from '@/lib/api/registry-browser';
import type { RegistryHiveDescriptor, RegistryHiveSession, RegistryHiveView } from '@/types/registryBrowser';
import type { RegistryBrowserContext } from '../types';
import { registryFileBelongsToContext, registrySessionMatches } from '../session-reference';

export function useRegistrySession(client: RegistryBrowserClient, context: RegistryBrowserContext) {
  const [session, setSession] = useState<RegistryHiveSession>();
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState<unknown>();
  const [requestedHive, setRequestedHive] = useState<RegistryHiveDescriptor>();
  const generation = useRef(0);
  const activeSession = useRef<string>();
  const release = useCallback(
    (id?: string) => {
      if (id) void client.closeHive({ caseId: context.caseId, sessionId: id }).catch(() => undefined);
    },
    [client, context.caseId],
  );
  useEffect(
    () => () => {
      generation.current += 1;
      release(activeSession.current);
    },
    [release],
  );
  const openHive = useCallback(
    async (hive: RegistryHiveDescriptor, view: RegistryHiveView = 'base') => {
      const token = ++generation.current;
      release(activeSession.current);
      activeSession.current = undefined;
      setSession(undefined);
      setError(undefined);
      setOpening(true);
      setRequestedHive(hive);
      try {
        if (!registryFileBelongsToContext(hive.fileRef, context)) {
          throw Object.assign(new Error('sourceMismatch'), { code: 'expiredSession' });
        }
        const opened = await client.openHive({
          caseId: context.caseId,
          fileRef: hive.fileRef,
          view,
        });
        if (generation.current !== token) {
          release(opened.sessionId);
          return undefined;
        }
        if (!registrySessionMatches(opened, hive.fileRef, context, view)) {
          release(opened.sessionId);
          throw Object.assign(new Error('sourceMismatch'), { code: 'expiredSession' });
        }
        activeSession.current = opened.sessionId;
        setSession(opened);
        return opened;
      } catch (failure) {
        if (generation.current === token) setError(failure);
        return undefined;
      } finally {
        if (generation.current === token) setOpening(false);
      }
    },
    [client, context, release],
  );
  const expire = useCallback(() => {
    generation.current += 1;
    release(activeSession.current);
    activeSession.current = undefined;
    setSession(undefined);
    setOpening(false);
    setError({ code: 'expiredSession' });
  }, [release]);
  return { session, opening, error, requestedHive, openHive, expire };
}
