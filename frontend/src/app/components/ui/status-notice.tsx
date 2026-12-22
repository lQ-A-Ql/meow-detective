import type { HTMLAttributes } from 'react';
import { cn } from './utils';

export type StatusNoticeTone = 'neutral' | 'warning' | 'error';

const toneClasses: Record<StatusNoticeTone, string> = {
  neutral: 'bg-forensics-soft text-forensics-muted',
  warning: 'bg-forensics-warning-bg text-forensics-warning-text',
  error: 'bg-forensics-error-bg text-forensics-error-text',
};

export function StatusNotice({
  tone = 'neutral',
  className,
  ...props
}: HTMLAttributes<HTMLDivElement> & { tone?: StatusNoticeTone }) {
  return (
    <div
      role="status"
      className={cn('rounded-shell border-0 px-4 py-3 text-[11px]', toneClasses[tone], className)}
      {...props}
    />
  );
}
