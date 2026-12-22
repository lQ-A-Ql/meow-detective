import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Puzzle } from '@/components/icons';
import { Badge } from '@/app/components/ui/badge';
import type { PluginModule } from '@/types/models';
import { EmptyLine, WarningList } from './helpers';

export interface PluginModulePanelViewProps {
  module: PluginModule;
  weChatPanel?: ReactNode;
  renderFamilyTable: (family: string, expectedCount: bigint) => ReactNode;
}

export function PluginModulePanelView({ module, weChatPanel, renderFamilyTable }: PluginModulePanelViewProps) {
  const { t } = useTranslation();
  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h3 className="flex flex-wrap items-center gap-2 text-[14px] font-light text-forensics-text">
            <Puzzle size={16} />
            <span>{module.displayName}</span>
          </h3>
          <div className="mt-1 flex flex-wrap items-center gap-2 text-[11px] text-forensics-muted">
            <Badge
              variant="secondary"
              className="rounded-none bg-forensics-panel-strong px-2 py-0.5 font-mono text-[10px] font-normal text-forensics-text-tertiary"
            >
              v{module.pluginVersion}
            </Badge>
            <span>
              {t('pluginModule.totalCount')}: {module.totalCount.toString()}
            </span>
          </div>
        </div>
      </div>
      {module.warnings.length > 0 ? <WarningList warnings={module.warnings} /> : null}
      {weChatPanel ? (
        weChatPanel
      ) : module.families.length === 0 ? (
        <EmptyLine text={t('pluginModule.empty.description')} />
      ) : (
        module.families.map((family) => (
          <section key={family.family}>
            <div className="mb-2 text-[12px] font-light text-forensics-text">
              {family.family} ({family.count.toString()})
            </div>
            {renderFamilyTable(family.family, family.count)}
          </section>
        ))
      )}
    </div>
  );
}
