import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { Checkbox } from '@/app/components/ui/checkbox';
import { Input } from '@/app/components/ui/input';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { StatusNotice } from '@/app/components/ui/status-notice';
import { EmptyState } from '@/components/data-display';
import { formatBytes } from '@/lib/format-bytes';
import type { ClusterWorkspaceModel } from '../model/use-cluster-workspace-model';

type Model = ClusterWorkspaceModel['storage'];

export function StorageInputSelector({ model }: { model: Model }) {
  const { t } = useTranslation();
  return (
    <aside className="flex w-72 shrink-0 flex-col border-r border-forensics-divider">
      <h2 className="p-3 font-medium">{t('storageWorkspace.inputs')}</h2>
      <ScrollArea className="min-h-0 flex-1">
        {model.rows.map((row) => (
          <SourceRow key={row.key} model={model} row={row} />
        ))}
        {!model.rows.length && <EmptyState>{t('storageWorkspace.noInputs')}</EmptyState>}
      </ScrollArea>
      <div className="grid gap-2 p-3">
        {model.invalid && <StatusNotice tone="error">{t('storageWorkspace.invalidRanges')}</StatusNotice>}
        <Button
          variant="forensicsOutline"
          size="sm"
          disabled={!model.canDiscover}
          onClick={() => model.discover('inspect')}
        >
          {t('storageWorkspace.inspect')}
        </Button>
        <Button variant="solid" size="sm" disabled={!model.canDiscover} onClick={() => model.discover('automatic')}>
          {t('storageWorkspace.discover', { count: model.selectedCount })}
        </Button>
      </div>
    </aside>
  );
}

function SourceRow({ model, row }: { model: Model; row: Model['rows'][number] }) {
  const { t } = useTranslation();
  const ranges = model.selection.get(row.key);
  return (
    <div className="space-y-2 px-3 py-2">
      <label className="flex cursor-pointer items-center gap-2">
        <Checkbox
          checked={!!ranges}
          disabled={model.running}
          onCheckedChange={(value) => model.setRanges(row.key, value === true ? [] : undefined)}
        />
        <span className="min-w-0">
          <span className="block truncate" title={row.name}>
            {row.name}
          </span>
          <span className="text-[10px] text-forensics-muted">{row.kind}</span>
        </span>
      </label>
      {ranges && (
        <fieldset disabled={model.running} className="space-y-2 pl-5">
          <legend>{t(ranges.length ? 'storageWorkspace.selectedRanges' : 'storageWorkspace.whole')}</legend>
          {ranges.map((range, index) => (
            <div className="flex items-center gap-1" key={index}>
              {(['start', 'length'] as const).map((field) => (
                <Input
                  key={field}
                  className="min-w-0"
                  aria-label={t(`storageTrace.${field}`)}
                  placeholder={t(`storageTrace.${field}`)}
                  value={range[field]}
                  maxLength={22}
                  onChange={(event) =>
                    model.setRanges(
                      row.key,
                      ranges.map((item, i) => (i === index ? { ...item, [field]: event.target.value } : item)),
                    )
                  }
                />
              ))}
              <Button
                size="xs"
                variant="forensicsGhost"
                onClick={() =>
                  model.setRanges(row.key, ranges.length === 1 ? undefined : ranges.filter((_, i) => i !== index))
                }
              >
                {t('storageWorkspace.removeRange')}
              </Button>
            </div>
          ))}
          <div className="flex flex-wrap gap-1">
            {row.partitions.map((part) => (
              <Button
                key={part.index}
                size="xs"
                variant="forensicsOutline"
                onClick={() =>
                  model.setRanges(row.key, [...ranges, { start: String(part.offset), length: String(part.length) }])
                }
              >
                {t('storageTrace.partition', { index: part.index, size: formatBytes(part.length) })}
              </Button>
            ))}
            <Button
              size="xs"
              variant="forensicsOutline"
              onClick={() => model.setRanges(row.key, [...ranges, { start: '', length: '' }])}
            >
              {t('storageWorkspace.addRange')}
            </Button>
          </div>
        </fieldset>
      )}
    </div>
  );
}
