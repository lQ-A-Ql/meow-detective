import { Badge } from '@/app/components/ui/badge';
import { Disclosure } from '@/app/components/ui/disclosure';
import type { StructureCoverageModel } from '../coverage-summary';

export function StructureCoverageView({ model }: { model: StructureCoverageModel }) {
  return (
    <section className="min-w-0 space-y-1" aria-label={model.title}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-forensics-text-secondary">{model.title}</span>
        <Badge variant="secondary">{model.completion}</Badge>
      </div>
      <dl className="grid min-w-0 grid-cols-[minmax(0,auto)_minmax(0,1fr)] gap-x-3 gap-y-1">
        {model.fields.map((field) => (
          <div key={field.label} className="contents">
            <dt className="text-forensics-muted">{field.label}</dt>
            <dd className="min-w-0 break-all whitespace-pre-wrap tabular-nums">{field.text}</dd>
          </div>
        ))}
      </dl>
      {model.groups.length ? (
        <Disclosure summary={model.detailsLabel}>
          <div className="space-y-2">
            {model.groups.map((group) => (
              <section key={group.label} aria-label={group.label}>
                <div className="text-forensics-text-secondary">{group.label}</div>
                <ul className="min-w-0 space-y-1">
                  {group.lines.map((line, index) => (
                    <li key={`${index}:${line}`} className="break-all whitespace-pre-wrap tabular-nums">
                      {line}
                    </li>
                  ))}
                </ul>
              </section>
            ))}
          </div>
        </Disclosure>
      ) : null}
    </section>
  );
}
