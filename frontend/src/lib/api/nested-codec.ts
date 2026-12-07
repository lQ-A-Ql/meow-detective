import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import type { NestedMaterialized } from '@/gen/proto/meow/nested/v1/nested_pb';
import { fileReferenceIdentity, requireFileReference } from '@/lib/evidence-reference';
import type { NestedEvidenceMaterialized } from '@/types/dataSource';

export function nestedMaterialized(
  value: NestedMaterialized,
  expectedSource: SourceRevisionRef,
): NestedEvidenceMaterialized {
  const lineage = value.lineage;
  if (!lineage || !value.derivedDataSourceId) throw new Error('Nested materialization lineage is incomplete');
  const parentFileRef = requireFileReference(lineage.parentFileRef);
  const [caseId, sourceId, revision] = fileReferenceIdentity(parentFileRef);
  if (
    caseId !== expectedSource.caseId ||
    sourceId !== expectedSource.sourceId ||
    revision !== expectedSource.revision.toString() ||
    lineage.derivedDataSourceId !== value.derivedDataSourceId
  ) {
    throw new Error('Nested materialization lineage does not match its input');
  }
  return { ...value, lineage: { ...lineage, parentFileRef } };
}
