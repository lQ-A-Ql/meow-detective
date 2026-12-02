import { useEffect, useState } from 'react';
import { subscribeToEvent } from '@/lib/events/subscribers';

export function useStructureQueryEpoch() {
  const [epoch, setEpoch] = useState(0);
  useEffect(() => {
    const advance = () => setEpoch((value) => value + 1);
    const unsubs = [subscribeToEvent('case-opened', advance), subscribeToEvent('case-closed', advance)];
    window.addEventListener('online', advance);
    window.addEventListener('focus', advance);
    window.addEventListener('structure-events-ready', advance);
    const visible = () => {
      if (document.visibilityState === 'visible') advance();
    };
    document.addEventListener('visibilitychange', visible);
    return () => {
      unsubs.forEach((unsubscribe) => unsubscribe());
      window.removeEventListener('online', advance);
      window.removeEventListener('focus', advance);
      window.removeEventListener('structure-events-ready', advance);
      document.removeEventListener('visibilitychange', visible);
    };
  }, []);
  return epoch;
}
