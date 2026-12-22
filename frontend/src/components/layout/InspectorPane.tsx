import { PropsWithChildren, ReactNode } from 'react';
import { Badge } from '@/app/components/ui/badge';
import { ScrollArea } from '@/app/components/ui/scroll-area';

interface InspectorPaneProps extends PropsWithChildren {
  title?: ReactNode;
  widthClassName?: string;
  subtitle?: ReactNode;
  className?: string;
  /** Short object-kind badge shown before the identity, e.g. file object / timeline event. */
  kind?: ReactNode;
  /** Pinned footer, so navigational actions never scroll away from the inspector. */
  actions?: ReactNode;
}

export function InspectorPane({
  title,
  widthClassName = 'w-72',
  subtitle,
  kind,
  actions,
  className,
  children,
}: InspectorPaneProps) {
  return (
    <aside className={`${widthClassName} shrink-0 bg-transparent flex flex-col ${className ?? ''}`}>
      {title || subtitle || kind ? (
        <div className="min-h-9 shrink-0 border-b border-forensics-divider bg-transparent px-3 py-1.5">
          <div className="flex items-center gap-2">
            {kind ? (
              <Badge
                variant="outline"
                className="px-1.5 py-0.5 text-[10px] uppercase tracking-wide text-forensics-muted"
              >
                {kind}
              </Badge>
            ) : null}
            {title ? (
              <div className="font-serif text-[11px] font-light tracking-wide text-forensics-text-tertiary">
                {title}
              </div>
            ) : null}
          </div>
          {subtitle ? (
            <div className="mt-1 truncate font-mono text-[10px] text-forensics-muted-light">{subtitle}</div>
          ) : null}
        </div>
      ) : null}
      <ScrollArea className="min-h-0 flex-1" viewportClassName="workspace-content">
        {children}
      </ScrollArea>
      {actions ? <div className="workspace-content shrink-0">{actions}</div> : null}
    </aside>
  );
}

export function InspectorSection({ title, children }: { title: ReactNode; children: ReactNode }) {
  return (
    <section className="space-y-2 pt-4 first:pt-0">
      <InspectorSectionTitle>{title}</InspectorSectionTitle>
      <div>{children}</div>
    </section>
  );
}

export function InspectorSectionTitle({ children, compact = false }: { children: ReactNode; compact?: boolean }) {
  return (
    <div
      className={
        compact
          ? 'mb-1 border-b border-forensics-border text-[10px] uppercase tracking-wide text-forensics-muted-light'
          : 'text-[11px] text-forensics-muted'
      }
    >
      {children}
    </div>
  );
}

export function InspectorValue({ value, mono, strong }: { value: ReactNode; mono?: boolean; strong?: boolean }) {
  return (
    <div
      className={[
        'break-all bg-transparent py-1 text-[12px]',
        mono ? 'font-mono' : 'font-sans',
        strong ? 'font-light text-forensics-text' : 'text-forensics-text-secondary',
      ].join(' ')}
    >
      {value}
    </div>
  );
}
