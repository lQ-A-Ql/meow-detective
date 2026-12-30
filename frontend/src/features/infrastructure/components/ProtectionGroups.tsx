import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import { KeyValueField } from '@/components/data-display';
import type { ProtectionGroup } from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import { useProtectionGroups } from '../model/use-protection-groups';

type Names = ReadonlyMap<string, string>;

export function ProtectionGroups({ groups, names }: { groups: ProtectionGroup[]; names: Names }) {
  const { t } = useTranslation();
  const { page, previous, next } = useProtectionGroups(groups);
  return (
    <>
      {page.map((group, index) => (
        <Group key={index} group={group} names={names} />
      ))}
      {(previous || next) && (
        <div className="flex gap-2">
          <Button variant="forensicsOutline" size="xs" disabled={!previous} onClick={previous}>
            {t('storageWorkspace.previousGroups')}
          </Button>
          <Button variant="forensicsOutline" size="xs" disabled={!next} onClick={next}>
            {t('storageWorkspace.nextGroups')}
          </Button>
        </div>
      )}
    </>
  );
}

function Group({ group, names }: { group: ProtectionGroup; names: Names }) {
  const { t } = useTranslation();
  return (
    <section className="space-y-1 border-t border-forensics-divider pt-2">
      <h3 className="font-medium">{group.layout}</h3>
      {group.pg !== undefined && (
        <KeyValueField
          label={t('storageWorkspace.pg')}
          value={t('storageWorkspace.pgVersion', { pg: group.pg, epoch: group.epoch?.toString() })}
        />
      )}
      {group.length > 0n && (
        <KeyValueField
          label={t('storageWorkspace.range')}
          value={t('storageTrace.bytes', { start: group.start.toString(), length: group.length.toString() })}
        />
      )}
      {group.stripeBytes > 0n && (
        <KeyValueField label={t('storageWorkspace.stripeBytes')} value={group.stripeBytes.toString()} />
      )}
      {group.stride > 0n && <KeyValueField label={t('storageWorkspace.stride')} value={group.stride.toString()} />}
      <KeyValueField label={t('storageWorkspace.slots')} value={group.slots.join(', ')} />
      <KeyValueField
        label={t('storageWorkspace.required')}
        value={t('storageWorkspace.coverage', { available: group.available, required: group.required })}
      />
      {group.available < group.required && <div>{t('storageWorkspace.insufficient')}</div>}
      {group.placementLevel && (
        <KeyValueField
          label={t(`storageWorkspace.${group.placementLevel}`)}
          value={group.placementDomains.join(', ')}
        />
      )}
      {group.sharedPlacement.length > 0 && (
        <KeyValueField label={t('storageWorkspace.sharedPlacement')} value={group.sharedPlacement.join(', ')} />
      )}
      {group.placementLevel && !group.sharedPlacement.length && (
        <div>{t(`storageWorkspace.verifiedPlacement.${group.placementLevel}`)}</div>
      )}
      {group.sharedRoots.length > 0 && (
        <KeyValueField
          label={t('storageWorkspace.sharedMedia')}
          value={group.sharedRoots.map((id) => names.get(id) ?? id).join(', ')}
        />
      )}
      {group.lostOnFailure.length > 0 && (
        <KeyValueField
          label={t('storageWorkspace.groupRisk')}
          value={group.lostOnFailure.map((id) => names.get(id) ?? id).join(', ')}
        />
      )}
    </section>
  );
}
