export type EvidenceLineageReference = ReturnType<typeof import('@/lib/api/lineage-codec').reference>;
export type EvidenceLineageScope = ReturnType<typeof import('@/lib/api/lineage-codec').scope>;
export type EvidenceLineageNodeSummary = ReturnType<typeof import('@/lib/api/lineage-codec').node>;
export type EvidenceLineageFactSummary = ReturnType<typeof import('@/lib/api/lineage-codec').fact>;
export type EvidenceLineageSupportSummary = ReturnType<typeof import('@/lib/api/lineage-codec').support>;
export type EvidenceLineageExecutionSummary = ReturnType<typeof import('@/lib/api/lineage-codec').execution>;
