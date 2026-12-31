import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { KeyValueField } from '@/components/data-display';
import type { StorageObject } from '@/types/infrastructure';
import type { ProtectionGroupsModel } from '../model/use-protection-groups';
import { formatBytes } from '@/lib/format-bytes';
import { faultLabel, kindLabel, stateLabel, storageRoleLabel } from '../logic/labels';
import { ProtectionGroups } from './ProtectionGroups';

export function StorageVersionDetails({
  item,
  protection,
  names,
  traceSource,
  available,
}: {
  item: StorageObject;
  protection: ProtectionGroupsModel;
  names: ReadonlyMap<string, string>;
  traceSource: (id: string, revision: bigint) => void;
  available: (id: string, revision: bigint) => boolean;
}) {
  const { t } = useTranslation();
  return (
    <div className="space-y-3 break-all p-4 text-[11px]">
      <h2 className="text-sm font-medium">{kindLabel(item.kind, t)}</h2>
      <KeyValueField label={t('clusterWorkspace.status')} value={stateLabel(item.state, t)} />
      <KeyValueField label={t('storageWorkspace.version')} value={item.versionId} />
      {item.publicationSources.map((id) => (
        <KeyValueField key={id} label={t('storageWorkspace.output')} value={names.get(id) ?? id} />
      ))}
      {item.missingSlots.length > 0 && (
        <KeyValueField label={t('storageWorkspace.missing')} value={item.missingSlots.join(', ')} />
      )}
      {item.missingDevices.length > 0 && (
        <KeyValueField label={t('storageWorkspace.missingDevices')} value={item.missingDevices.join(', ')} />
      )}
      <KeyValueField
        label={t('storageWorkspace.faultDomain')}
        value={t(`storageWorkspace.${faultLabel(item.faultStatus)}`)}
      />
      {item.sharedRoots.length > 0 && (
        <div>
          {t('storageWorkspace.shared', { names: item.sharedRoots.map((id) => names.get(id) ?? id).join(', ') })}
        </div>
      )}
      {item.faultStatus === 'DEGRADED' && item.faultReasons.includes('FAULT_DOMAIN_UNPROVEN') && (
        <div>{t('storageWorkspace.unproven')}</div>
      )}
      <ProtectionGroups model={protection} names={names} />
      {item.members.map((member, ordinal) => (
        <section key={ordinal} className="space-y-1 border-t border-forensics-divider pt-3">
          <h3 className="font-medium">{names.get(member.sourceId) ?? member.sourceId}</h3>
          <KeyValueField label={t('storageWorkspace.revision')} value={member.revision.toString()} />
          <KeyValueField label={t('storageWorkspace.device')} value={member.deviceId} />
          {member.role && <KeyValueField label={t('clusterSnapshots.role')} value={storageRoleLabel(member.role, t)} />}
          {member.nativeVersion && (
            <KeyValueField label={t('storageWorkspace.nativeVersion')} value={member.nativeVersion} />
          )}
          {member.slot !== undefined && (
            <KeyValueField label={t('storageWorkspace.slot')} value={member.slot.toString()} />
          )}
          <KeyValueField
            label={t('storageWorkspace.range')}
            value={
              member.start !== undefined && member.length !== undefined
                ? t('storageWorkspace.bytes', { start: member.start.toString(), length: formatBytes(member.length) })
                : t('storageWorkspace.unknownRange')
            }
          />
          <KeyValueField
            label={t('storageWorkspace.roots')}
            value={member.rootIds.map((id) => names.get(id) ?? id).join(', ')}
          />
          {available(member.sourceId, member.revision) && (
            <Button
              shape="pill"
              size="xs"
              variant="forensicsOutline"
              onClick={() => traceSource(member.sourceId, member.revision)}
            >
              {t('storageTrace.title')}
            </Button>
          )}
        </section>
      ))}
      <h3 className="font-medium">{t('storageWorkspace.receipts')}</h3>
      {item.evidenceIds.map((id) => (
        <div className="font-mono text-[10px] text-forensics-muted" key={id}>
          {id}
        </div>
      ))}
    </div>
  );
}
