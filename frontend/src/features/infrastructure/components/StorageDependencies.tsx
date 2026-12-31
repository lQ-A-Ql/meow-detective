import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Input } from '@/app/components/ui/input';
import { Label } from '@/app/components/ui/label';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { EmptyState, KeyValueField } from '@/components/data-display';
import { sourceKindLabel } from '@/lib/data-source-utils';
import { formatBytes } from '@/lib/format-bytes';
import type { StorageDependencyModel } from '../model/use-storage-dependencies';

export function StorageDependencies({ model }: { model: StorageDependencyModel }) {
  const { t } = useTranslation();
  const { current, links } = model;
  return (
    <div className="flex min-h-0 flex-1 text-xs">
      <ScrollArea className="w-64 shrink-0 border-r border-forensics-divider">
        <h2 className="p-3 font-medium">{t('storageWorkspace.inputs')}</h2>
        {model.rows.map((row) => (
          <Button
            key={row.id}
            shape="row"
            variant="forensicsGhost"
            className="h-auto w-full justify-start px-3 py-2 text-left"
            aria-pressed={row === current}
            onClick={() => model.select(row.id, row.revision)}
          >
            <span className="min-w-0">
              <span className="block truncate">{row.name}</span>
              <span className="text-[10px] text-forensics-muted">{sourceKindLabel(row.source.kind)}</span>
            </span>
          </Button>
        ))}
        {!model.rows.length && <EmptyState>{t('storageWorkspace.noInputs')}</EmptyState>}
      </ScrollArea>
      {current && links ? (
        <>
          <ScrollArea className="w-72 shrink-0 border-r border-forensics-divider">
            <div className="space-y-3 break-all p-4">
              <h2 className="font-medium">{current.name}</h2>
              <KeyValueField label={t('storageWorkspace.revision')} value={current.revision.toString()} />
              {(['parents', 'children'] as const).map((direction) => (
                <section key={direction} className="space-y-1 border-t border-forensics-divider pt-3">
                  <h3>{t(`storageTrace.${direction}`, { count: links[direction].length })}</h3>
                  {links[direction].map((link) => (
                    <Button
                      key={link.id}
                      variant="forensicsGhost"
                      shape="row"
                      className="h-auto w-full justify-start whitespace-normal py-2 text-left"
                      disabled={!model.available(link.id, link.revision)}
                      onClick={() => model.select(link.id, link.revision!)}
                    >
                      {link.name} · {t('storageTrace.revision', { value: link.revision?.toString() })}
                    </Button>
                  ))}
                </section>
              ))}
              {model.canMap &&
                current.source.partitions.map((partition) => (
                  <Button
                    key={partition.index}
                    shape="pill"
                    variant="forensicsOutline"
                    size="xs"
                    className="w-full justify-start"
                    onClick={() => model.change(partition.offset.toString(), partition.length.toString())}
                  >
                    {t('storageTrace.partition', { index: partition.index, size: formatBytes(partition.length) })}
                  </Button>
                ))}
            </div>
          </ScrollArea>
          <ScrollArea className="min-w-0 flex-1">
            {model.canMap ? <RangePlan model={model} /> : <EmptyState>{t('storageTrace.noMapping')}</EmptyState>}
          </ScrollArea>
        </>
      ) : (
        <EmptyState>{t('storageTrace.select')}</EmptyState>
      )}
    </div>
  );
}

function RangePlan({ model }: { model: StorageDependencyModel }) {
  const { t } = useTranslation();
  return (
    <div className="space-y-3 p-4">
      <h2 className="font-medium">{t('storageTrace.plan')}</h2>
      <div className="flex flex-wrap items-end gap-2">
        <Label className="block min-w-32 flex-1 space-y-1 text-xs">
          {t('storageTrace.start')}
          <Input value={model.start} maxLength={22} onChange={(e) => model.change(e.target.value, model.length)} />
        </Label>
        <Label className="block min-w-32 flex-1 space-y-1 text-xs">
          {t('storageTrace.length')}
          <Input value={model.length} maxLength={22} onChange={(e) => model.change(model.start, e.target.value)} />
        </Label>
        <Button shape="pill" variant="solid" size="sm" disabled={!model.canSubmit} onClick={model.submit}>
          {t(model.loading ? 'common.loading' : 'storageTrace.lookup')}
        </Button>
      </div>
      {model.invalid && <StatusNotice tone="error">{t('storageTrace.invalid')}</StatusNotice>}
      {model.error && <StatusNotice tone="error">{model.error}</StatusNotice>}
      {model.domains?.roots && <KeyValueField label={t('storageWorkspace.roots')} value={model.domains.roots} />}
      {model.domains?.shared && (
        <KeyValueField label={t('storageWorkspace.sharedMedia')} value={model.domains.shared} />
      )}
      {model.domains?.lost && <KeyValueField label={t('storageWorkspace.lost')} value={model.domains.lost} />}
      {model.operations.length > 0 && !model.domains && <div>{t('storageWorkspace.unproven')}</div>}
      {model.operations.map((node) => (
        <section key={node.id} className="space-y-1 break-all border-t border-forensics-divider pt-3">
          <h3 className="font-medium">
            {node.ordinal}. {t(`storageTrace.operations.${node.kind}`)}
            {node.root && ` · ${t('storageTrace.output')}`}
          </h3>
          {node.source && (
            <div>
              {node.source.name} · {t('storageTrace.revision', { value: node.source.revision.toString() })}
            </div>
          )}
          {node.range && (
            <KeyValueField
              label={t('storageWorkspace.range')}
              value={t('storageTrace.bytes', {
                start: node.range.start.toString(),
                length: node.range.length.toString(),
              })}
            />
          )}
          {node.version && <KeyValueField label={t('storageWorkspace.version')} value={node.version} />}
          {node.inputs.length > 0 && <KeyValueField label={t('storageTrace.inputs')} value={node.inputs.join(', ')} />}
        </section>
      ))}
      {model.more && (
        <Button shape="pill" variant="forensicsGhost" size="xs" onClick={model.loadMore}>
          {t('storageTrace.more')}
        </Button>
      )}
    </div>
  );
}
