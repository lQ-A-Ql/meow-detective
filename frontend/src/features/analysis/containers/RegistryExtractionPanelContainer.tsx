import { NativeRegistryBrowserContainer } from '@/features/registry-browser';
import { RegistryHardwareContainer } from '@/features/registry-hardware';
import type { RegistryExtractionSummary, RegistryStructuredSummary } from '@/types/models';
import { useRegistryPanelModel } from '../hooks/use-registry-panel-model';
import { RegistryExtractionPanelView } from '../components/panels/RegistryExtractionPanelView';

export function RegistryExtractionPanelContainer({
  summary,
  structured,
  dataSourceId,
}: {
  summary?: RegistryExtractionSummary;
  structured?: RegistryStructuredSummary;
  dataSourceId?: string;
}) {
  const model = useRegistryPanelModel(summary, structured);
  return (
    <RegistryExtractionPanelView
      model={model}
      hardwarePanel={
        model.activeTab === 'hardware' ? (
          <RegistryHardwareContainer
            devices={model.data?.hardwareDevices ?? []}
            warnings={model.data?.warnings ?? []}
          />
        ) : null
      }
      rawBrowserPanel={
        model.activeTab === 'raw' ? (
          dataSourceId ? (
            <NativeRegistryBrowserContainer dataSourceId={dataSourceId} />
          ) : null
        ) : null
      }
      hasDataSource={Boolean(dataSourceId)}
    />
  );
}
