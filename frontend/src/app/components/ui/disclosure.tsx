import type { ComponentProps, ReactNode } from 'react';
import { cn } from './utils';

export function Disclosure({
  summary,
  children,
  className,
  summaryClassName,
  contentClassName,
  ...props
}: ComponentProps<'details'> & {
  summary: ReactNode;
  summaryClassName?: string;
  contentClassName?: string;
}) {
  return (
    <details className={cn('mt-2 text-forensics-muted', className)} {...props}>
      <summary
        className={cn('cursor-pointer focus-visible:outline focus-visible:outline-forensics-text', summaryClassName)}
      >
        {summary}
      </summary>
      <div className={cn('mt-1 break-words whitespace-pre-wrap', contentClassName)}>{children}</div>
    </details>
  );
}
