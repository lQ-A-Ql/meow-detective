import { Badge } from '@/app/components/ui/badge';
import { Button } from '@/app/components/ui/button';
import { Disclosure } from '@/app/components/ui/disclosure';
import type { useStructureTargetLineage } from '../hooks/use-structure-target-lineage';
import { StructureCoverageView } from './StructureCoverageView';

export function StructureLineageView({ state }: { state: ReturnType<typeof useStructureTargetLineage> }) {
  const model = state.model;
  return (
    <section className="min-w-0 space-y-2" aria-label={model.title}>
      <div className="flex flex-wrap gap-2">
        {model.references.map((reference) => (
          <Button
            key={reference.index}
            shape="pill"
            variant="solid"
            disabled={model.referenceIndex === reference.index}
            onClick={() => state.selectReference(reference.index)}
          >
            {reference.label}
          </Button>
        ))}
        <Button
          shape="pill"
          variant="solid"
          disabled={model.direction === 'reverse'}
          onClick={() => state.setDirection('reverse')}
        >
          {model.labels.reverse}
        </Button>
        <Button
          shape="pill"
          variant="solid"
          disabled={model.direction === 'forward'}
          onClick={() => state.setDirection('forward')}
        >
          {model.labels.forward}
        </Button>
        <Button shape="pill" variant="solid" onClick={state.toggleExecution}>
          {model.includeExecution ? model.labels.hideExecution : model.labels.includeExecution}
        </Button>
      </div>
      {model.loadingText ? <div role="status">{model.loadingText}</div> : null}
      {model.errorText ? <div role="alert">{model.errorText}</div> : null}
      {model.emptyText ? <div>{model.emptyText}</div> : null}
      {model.rows.map((row) => (
        <section key={row.key} className="min-w-0 space-y-1" aria-label={row.title}>
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-forensics-text-secondary">{row.title}</span>
            {row.badge ? (
              <Badge variant={row.badge.conflict ? 'destructive' : 'secondary'}>{row.badge.text}</Badge>
            ) : null}
          </div>
          <dl className="grid min-w-0 grid-cols-[minmax(0,auto)_minmax(0,1fr)] gap-x-3 gap-y-1">
            {row.fields.map((field, index) => (
              <div key={`${field.label}:${index}`} className="contents">
                <dt className="text-forensics-muted">{field.label}</dt>
                <dd className="min-w-0 break-all whitespace-pre-wrap tabular-nums">{field.text}</dd>
              </div>
            ))}
          </dl>
          {row.groups.map((group) => (
            <Disclosure key={group.title} summary={group.title}>
              <ul className="min-w-0 space-y-1">
                {group.lines.map((line, index) => (
                  <li key={index} className="break-all whitespace-pre-wrap">
                    {line}
                  </li>
                ))}
              </ul>
            </Disclosure>
          ))}
          {row.coverage ? <StructureCoverageView model={row.coverage} /> : null}
        </section>
      ))}
      {model.snapshot.map((field) => (
        <div key={field.label} className="break-all">
          {field.label}: {field.text}
        </div>
      ))}
      {model.limits.map((limit) => (
        <div key={limit}>{limit}</div>
      ))}
      <div className="flex flex-wrap gap-2">
        {state.hasPrevious ? (
          <Button shape="pill" variant="solid" disabled={state.loading} onClick={state.previous}>
            {model.labels.previous}
          </Button>
        ) : null}
        {state.hasNext ? (
          <Button shape="pill" variant="solid" disabled={state.loading} onClick={state.next}>
            {model.labels.next}
          </Button>
        ) : null}
        {model.errorText ? (
          <Button shape="pill" variant="solid" onClick={state.reload}>
            {model.labels.reload}
          </Button>
        ) : null}
      </div>
    </section>
  );
}
