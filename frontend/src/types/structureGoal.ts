export type StructureGoal = ReturnType<typeof import('@/lib/api/structure-codec').goalName>;
export type StructureGoalMetadata = ReturnType<typeof import('@/lib/api/structure-page-codec').goalMetadata>;
export type StructureGoalSupport = ReturnType<typeof import('@/lib/api/structure-page-codec').goalSupport>;
export type StructureGoalDiagnostic = ReturnType<typeof import('@/lib/api/structure-failure-codec').goalFailure>;
export type StructureGoalTargetDiagnostic = ReturnType<
  typeof import('@/lib/api/structure-failure-codec').targetFailure
>;
