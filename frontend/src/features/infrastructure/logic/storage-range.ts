import type { ReadOperation, ReadOperationPlan } from '@/gen/proto/meow/structure/operations/v1/operations_pb';
import { parseOffsetInput } from '@/lib/hex-offset-parser';
import type { DataSourceSummary } from '@/types/models';

export function storageRange(startText: string, lengthText: string) {
  const start = parseOffsetInput(startText);
  const length = parseOffsetInput(lengthText);
  if (start === null || length === null || length === 0n || start + length >= 1n << 64n) return undefined;
  return { start, length };
}

export function dependencies(sources: DataSourceSummary[], selected: DataSourceSummary) {
  const revision = selected.capture?.source?.revision;
  const parents = (selected.derivation?.parents ?? []).map((parent) => ({
    id: parent.dataSourceId,
    name: parent.name,
    revision: parent.revision,
  }));
  const children = sources
    .filter((source) =>
      source.derivation?.parents.some((parent) => parent.dataSourceId === selected.id && parent.revision === revision),
    )
    .map((source) => ({ id: source.id, name: source.name, revision: source.capture?.source?.revision }));
  return { parents, children };
}

function operationInputs(operation: ReadOperation['operation']) {
  switch (operation.case) {
    case 'window':
    case 'verifyUnit':
      return operation.value.input ? [operation.value.input] : [];
    case 'mapExtents':
    case 'interleave':
    case 'resolveReference':
    case 'decodeContent':
    case 'lookupNamespace':
      return operation.value.inputs;
    case 'selectReplica':
      return operation.value.selected ? [operation.value.selected] : [];
    case 'nativeReplicaComparison':
      return operation.value.copies;
    case 'recoverRange':
      return operation.value.helpers;
    case 'nativeRecovery': {
      const { direct, helpers } = operation.value;
      return direct ? [direct, ...helpers] : helpers;
    }
    case 'applyOverlay':
      return operation.value.orderedLayers;
    default:
      return [];
  }
}

export function storageOperations(plan: ReadOperationPlan, names: ReadonlyMap<string, string>) {
  const ordinals = new Map(plan.operations.map((node, index) => [node.id, index + 1]));
  return plan.operations.map(({ id, operation, outputRange }, index) => {
    const source =
      operation.case === 'readBackingRange'
        ? operation.value.backing?.capture?.source
        : operation.case === 'nativeRange'
          ? operation.value.capture?.source
          : undefined;
    const mapping = operation.value && 'mapping' in operation.value ? operation.value.mapping : undefined;
    return {
      id,
      ordinal: index + 1,
      kind: operation.case,
      root: id === plan.rootOperationId,
      range: outputRange,
      version: mapping?.objectVersion,
      source: source && { name: names.get(source.sourceId) ?? source.sourceId, revision: source.revision },
      inputs: operationInputs(operation).map((input) => ordinals.get(input.operationId)),
    };
  });
}
