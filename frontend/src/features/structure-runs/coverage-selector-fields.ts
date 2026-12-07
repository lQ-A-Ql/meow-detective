import { toJson } from '@bufbuild/protobuf';
import type { TFunction } from 'i18next';
import { TargetSelectorSchema, type TargetSelector } from '@/gen/proto/meow/structure/selectors/v1/selector_pb';
import type { ByteRange, VersionBoundary } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';

export function coverageSelectorFields(selector: TargetSelector, translate: TFunction) {
  const target = selector.target;
  if (!target.case) throw new Error('Missing target selector');
  const field = (name: string, text: string) => ({ label: translate(`structureRun.coverage.${name}`), text });
  const fields = [field('viewId', target.value.viewId)];
  const range = (value: ByteRange | undefined) => {
    if (value)
      fields.push(
        field(
          'unresolvedRequest',
          translate('structureRun.coverage.byteRange', {
            start: value.start.toString(),
            length: value.length.toString(),
          }),
        ),
      );
  };
  const version = (value: VersionBoundary | undefined) => {
    if (!value) throw new Error('Missing selector version');
    fields.push(
      field('adapterId', value.adapterId),
      field('nativeKind', value.nativeKind),
      field('nativeVersion', value.nativeValue),
      field('versionWitness', value.witnessSha256),
    );
  };
  switch (target.case) {
    case 'block':
      range(target.value.range);
      break;
    case 'file':
      fields.push(field('snapshotId', target.value.namespaceSnapshot), field('fileEntryId', target.value.fileEntryId));
      if (target.value.stream !== undefined) fields.push(field('stream', target.value.stream));
      range(target.value.range);
      break;
    case 'object':
      fields.push(
        field('nativeNamespace', target.value.nativeNamespace),
        field('objectId', target.value.objectId),
        field('objectVersion', target.value.objectVersion),
      );
      range(target.value.range);
      break;
    case 'key':
      fields.push(field('nativeNamespace', target.value.nativeNamespace));
      version(target.value.boundary);
      break;
    case 'namespace':
      fields.push(field('snapshotId', target.value.namespaceSnapshot), field('rootId', target.value.rootId));
      break;
    case 'event':
      fields.push(
        field('sequenceDomain', target.value.sequenceDomain),
        field('ordering', translate(`structureRun.coverage.orderings.${target.value.ordering}`)),
      );
      version(target.value.boundary);
      break;
    case 'runtime':
      fields.push(field('snapshotId', target.value.snapshotId), field('stateKind', target.value.stateKind));
      break;
  }
  return { fields, json: JSON.stringify(toJson(TargetSelectorSchema, selector)) };
}
