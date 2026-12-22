import { useCallback, useEffect, useMemo, useState, type KeyboardEvent } from 'react';

export interface CommandPaletteItem {
  id: string;
  label: string;
  group: string;
  run: () => void;
}

export function useCommandPaletteModel(commands: CommandPaletteItem[]) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);

  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setOpen((current) => !current);
        setQuery('');
        setActive(0);
      }
      if (event.key === 'Escape') setOpen(false);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return needle ? commands.filter((command) => command.label.toLowerCase().includes(needle)) : commands;
  }, [commands, query]);

  const activeIndex = filtered.length ? Math.min(active, filtered.length - 1) : 0;

  const runAt = useCallback(
    (index: number) => {
      const command = filtered[index];
      if (!command) return;
      setOpen(false);
      command.run();
    },
    [filtered],
  );

  const handleQueryChange = useCallback((value: string) => {
    setQuery(value);
    setActive(0);
  }, []);

  const handleInputKeyDown = useCallback(
    (event: KeyboardEvent<HTMLInputElement>) => {
      if (event.key === 'ArrowDown') {
        event.preventDefault();
        setActive((index) => Math.min(index + 1, Math.max(0, filtered.length - 1)));
      } else if (event.key === 'ArrowUp') {
        event.preventDefault();
        setActive((index) => Math.max(index - 1, 0));
      } else if (event.key === 'Enter') {
        event.preventDefault();
        runAt(activeIndex);
      }
    },
    [activeIndex, filtered.length, runAt],
  );

  return {
    open,
    setOpen,
    query,
    filtered,
    activeIndex,
    setActive,
    runAt,
    handleQueryChange,
    handleInputKeyDown,
  };
}
