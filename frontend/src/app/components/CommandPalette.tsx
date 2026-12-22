import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Dialog, DialogContent, DialogTitle } from '@/app/components/ui/dialog';
import { Input } from '@/app/components/ui/input';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { cn } from '@/app/components/ui/utils';
import { useCommandPaletteModel, type CommandPaletteItem } from '@/hooks/use-command-palette-model';

export type { CommandPaletteItem };

/**
 * Keyboard entry point for the whole workbench. Built strictly on shared Dialog, Input,
 * ScrollArea and Button primitives while delegating keyboard state to useCommandPaletteModel.
 */
export function CommandPalette({ commands }: { commands: CommandPaletteItem[] }) {
  const { t } = useTranslation();
  const model = useCommandPaletteModel(commands);

  return (
    <Dialog open={model.open} onOpenChange={model.setOpen}>
      <DialogContent
        hideClose
        aria-describedby={undefined}
        aria-label={t('commandPalette.label')}
        className="top-24 max-w-lg translate-y-0 gap-0 overflow-hidden rounded-ctl border border-forensics-border-strong bg-forensics-surface p-0 sm:max-w-lg"
      >
        <DialogTitle className="sr-only">{t('commandPalette.label')}</DialogTitle>
        <Input
          autoFocus
          value={model.query}
          onChange={(event) => model.handleQueryChange(event.target.value)}
          onKeyDown={model.handleInputKeyDown}
          placeholder={t('commandPalette.placeholder')}
          aria-label={t('commandPalette.placeholder')}
          className="h-11 w-full rounded-none border-0 border-b border-forensics-border bg-transparent px-4 text-[13px] text-forensics-text"
        />
        <ScrollArea className="max-h-80">
          <div role="listbox" aria-label={t('commandPalette.label')} className="py-1">
            {model.filtered.length === 0 ? (
              <div className="px-4 py-6 text-center text-[12px] text-forensics-muted">{t('commandPalette.empty')}</div>
            ) : (
              model.filtered.map((command, index) => (
                <Button
                  key={command.id}
                  type="button"
                  shape="row"
                  variant="forensicsGhost"
                  role="option"
                  aria-selected={index === model.activeIndex}
                  onMouseEnter={() => model.setActive(index)}
                  onClick={() => model.runAt(index)}
                  className={cn(
                    'flex h-auto w-full items-center justify-between gap-3 rounded-none px-4 py-2 text-left text-[12px] text-forensics-text',
                    index === model.activeIndex ? 'bg-forensics-hover' : 'bg-transparent',
                  )}
                >
                  <span>{command.label}</span>
                  <span className="text-[10px] uppercase tracking-wide text-forensics-muted-light">
                    {command.group}
                  </span>
                </Button>
              ))
            )}
          </div>
        </ScrollArea>
        <div className="border-t border-forensics-border px-4 py-2 text-[10px] text-forensics-muted-light">
          {t('commandPalette.hint')}
        </div>
      </DialogContent>
    </Dialog>
  );
}
