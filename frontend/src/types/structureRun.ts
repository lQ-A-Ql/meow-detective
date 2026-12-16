import type { MessageInitShape } from '@bufbuild/protobuf';
import type { RunScopeSchema } from '@/gen/proto/meow/structure/v1/run_pb';
export type StructureRunRecoveryFailure = NonNullable<
  ReturnType<typeof import('@/lib/api/structure-codec').recoveryFailure>
>;
export type StructureRunSummary = ReturnType<typeof import('@/lib/api/structure-codec').summary>;
export type StructureRunSubmissionResult = ReturnType<typeof import('@/lib/api/structure-codec').runReference>;
export type StructureRunState = ReturnType<typeof import('@/lib/api/structure-codec').runState>;
export type StructureActivityState = ReturnType<typeof import('@/lib/api/structure-codec').activityState>;
export type StructureTargetStatus = ReturnType<typeof import('@/lib/api/structure-codec').targetStatus>;
export type StructureTarget = ReturnType<typeof import('@/lib/api/structure-page-codec').target>;
export type StructureTargetPage = ReturnType<typeof import('@/lib/api/structure-page-codec').targetPage>;
export type StructureActivity = ReturnType<typeof import('@/lib/api/structure-page-codec').activity>;
export type StructureActivityPage = ReturnType<typeof import('@/lib/api/structure-page-codec').activityPage>;
export type StructureRunEventPage = ReturnType<typeof import('@/lib/api/structure-page-codec').eventPage>;
export type StructureRunEvent = StructureRunEventPage['entries'][number];
export type StructureRunEventPayload = StructureRunEvent['event'];
export type StructureRunScope = MessageInitShape<typeof RunScopeSchema>;
