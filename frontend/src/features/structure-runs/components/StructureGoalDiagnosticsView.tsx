import { Badge } from '@/app/components/ui/badge';
import { Button } from '@/app/components/ui/button';
import { Disclosure } from '@/app/components/ui/disclosure';
import type { useStructureGoalDiagnostics } from '../hooks/use-structure-goal-diagnostics';

export function StructureGoalDiagnosticsView({ state }: { state: ReturnType<typeof useStructureGoalDiagnostics> }) {
  const model = state.model;
  return (
    <section className="min-w-0 space-y-2" aria-label={model.title}>
      <div className="text-forensics-text-secondary">{model.title}</div>
      {model.loadingText ? <div role="status">{model.loadingText}</div> : null}
      {model.errorText ? <div role="alert">{model.errorText}</div> : null}
      {model.emptyText ? <div>{model.emptyText}</div> : null}
      {model.rows.map((row) => (
        <div key={row.key} className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <span>{row.consumer}</span>
            <span>{row.goal}</span>
            {row.profile ? <span>{row.profile}</span> : null}
            <Badge variant={row.incomplete ? 'destructive' : 'secondary'}>{row.status}</Badge>
          </div>
          {row.diagnostic ? <div className="whitespace-pre-wrap">{row.diagnostic}</div> : null}
          <Disclosure
            open={state.selectedKey === row.key}
            onToggle={(event) => state.selectSupport(row.key, event.currentTarget.open)}
            summary={model.labels.support}
          >
            {state.selectedKey === row.key ? (
              <div className="space-y-2">
                {model.supportLoadingText ? <div role="status">{model.supportLoadingText}</div> : null}
                {model.supportErrorText ? <div role="alert">{model.supportErrorText}</div> : null}
                {model.supportEmptyText ? <div>{model.supportEmptyText}</div> : null}
                {state.support.entries.map((support) => (
                  <dl key={`${support.workKey}:${support.evidenceId ?? ''}`} className="min-w-0 space-y-1">
                    <dt className="text-forensics-muted">{model.labels.work}</dt>
                    <dd className="break-all">{support.workKey}</dd>
                    <dt className="text-forensics-muted">{model.labels.evidence}</dt>
                    <dd className="break-all">{support.evidenceId ?? model.labels.noEvidence}</dd>
                  </dl>
                ))}
                <div className="flex flex-wrap gap-2">
                  {state.support.hasPrevious ? (
                    <Button
                      shape="pill"
                      variant="solid"
                      disabled={state.support.loading}
                      onClick={state.support.previous}
                    >
                      {model.labels.previousSupport}
                    </Button>
                  ) : null}
                  {state.support.hasNext ? (
                    <Button shape="pill" variant="solid" disabled={state.support.loading} onClick={state.support.next}>
                      {model.labels.moreSupport}
                    </Button>
                  ) : null}
                </div>
              </div>
            ) : null}
          </Disclosure>
        </div>
      ))}
      <div className="flex flex-wrap gap-2">
        {state.moreGoals ? (
          <Button shape="pill" variant="solid" onClick={state.loadMore}>
            {model.labels.moreGoals}
          </Button>
        ) : null}
        {model.errorText || model.supportErrorText ? (
          <Button shape="pill" variant="solid" onClick={state.reload}>
            {model.labels.refresh}
          </Button>
        ) : null}
      </div>
    </section>
  );
}
