import { AlertCircle } from '@/components/icons';
import { useTranslation } from 'react-i18next';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import type { DrawerIssue } from '@/features/jobs/model/bottom-drawer-model';
import { Link } from 'react-router';
import { Button } from '@/app/components/ui/button';

export function DrawerIssueCard({ issue }: { issue: DrawerIssue }) {
  const { t } = useTranslation();
  const isError = issue.severity === 'error';

  return (
    <div
      className={`rounded-shell p-3 text-[11px] ${
        isError ? 'bg-forensics-error-bg text-forensics-error-text' : 'bg-forensics-soft text-forensics-text'
      }`}
    >
      <div className="flex items-start gap-2">
        <AlertCircle
          size={12}
          className={`mt-0.5 shrink-0 ${isError ? 'text-forensics-error-text' : 'text-forensics-warning'}`}
        />
        <div className="min-w-0 flex-1">
          <div className="break-words font-light">{issue.title}</div>
          <div
            className={`mt-1 whitespace-pre-wrap break-words ${
              isError ? 'text-forensics-error-text/90' : 'text-forensics-muted'
            }`}
          >
            {issue.detail}
          </div>
        </div>
      </div>
      {issue.meta.length > 0 ? (
        <div className="mt-2 grid grid-cols-2 gap-1.5">
          {issue.meta.map((item) => (
            <div
              key={`${item.label}-${item.value}`}
              className={`rounded-shell px-2 py-1 ${isError ? 'bg-forensics-surface/60' : 'bg-forensics-paper'}`}
            >
              <span className={isError ? 'text-forensics-error-text/80' : 'text-forensics-muted-light'}>
                {item.label}:{' '}
              </span>
              <span className="break-all font-mono">{item.value}</span>
            </div>
          ))}
        </div>
      ) : null}
      {issue.suggestion ? (
        <div
          className={`mt-2 rounded-shell px-2.5 py-1.5 ${isError ? 'bg-forensics-surface/60' : 'bg-forensics-paper'}`}
        >
          <span className="font-light">{t('bottomDrawer.issues.suggestion')}: </span>
          <span className="break-words">{issue.suggestion}</span>
        </div>
      ) : null}
      {issue.details ? (
        <ScrollArea
          className={`mt-2 max-h-28 rounded-shell ${
            isError
              ? 'bg-forensics-surface/70 text-forensics-error-text'
              : 'bg-forensics-paper text-forensics-text-tertiary'
          }`}
          showHorizontalScrollbar
        >
          <pre className="whitespace-pre-wrap break-words px-2 py-1.5 font-mono text-[10px]">{issue.details}</pre>
        </ScrollArea>
      ) : null}
      {issue.jobId ? (
        <Button shape="pill" variant="solid" size="sm" asChild>
          <Link to={`/logs?jobId=${encodeURIComponent(issue.jobId)}`}>{t('logs.title')}</Link>
        </Button>
      ) : null}
    </div>
  );
}
