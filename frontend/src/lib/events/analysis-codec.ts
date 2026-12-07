import {
  AnalysisExtractionPhase,
  AnalysisWorkStage,
  FileExtractionPhase,
  type AnalysisExtractionProgress as WireExtraction,
  type FileExtractionProgress as WireFile,
} from '@/gen/proto/meow/events/analysis/v1/analysis_pb';
import type { AnalysisExtractionProgress, AnalysisWorkProgress } from '@/types/analysis';
import type { FileExtractionProgress } from '@/types/files';
import { eventLabel } from './import-codec';

const phases = {
  [AnalysisExtractionPhase.DISCOVERING]: 'discovering',
  [AnalysisExtractionPhase.PREPARING]: 'preparing',
  [AnalysisExtractionPhase.EXTRACTING]: 'extracting',
  [AnalysisExtractionPhase.PERSISTING]: 'persisting',
  [AnalysisExtractionPhase.COMPLETED]: 'completed',
  [AnalysisExtractionPhase.FAILED]: 'failed',
} as const satisfies Record<
  Exclude<AnalysisExtractionPhase, AnalysisExtractionPhase.UNSPECIFIED>,
  AnalysisExtractionProgress['phase']
>;

const stages = {
  [AnalysisWorkStage.ADMISSION]: 'admission',
  [AnalysisWorkStage.DISCOVERY]: 'discovery',
  [AnalysisWorkStage.CHECKPOINT_VALIDATION]: 'checkpointValidation',
  [AnalysisWorkStage.REGISTRY_PRELOAD]: 'registryPreload',
  [AnalysisWorkStage.BROWSER_PRELOAD]: 'browserPreload',
  [AnalysisWorkStage.SYSTEMD_PRELOAD]: 'systemdPreload',
  [AnalysisWorkStage.TIMEZONE_PRELOAD]: 'timezonePreload',
  [AnalysisWorkStage.GENERATION_VERIFY]: 'generationVerify',
  [AnalysisWorkStage.GENERATION_CLONE]: 'generationClone',
  [AnalysisWorkStage.REPLACEMENT_DELETE]: 'replacementDelete',
  [AnalysisWorkStage.PROCESSING]: 'processing',
  [AnalysisWorkStage.COUNT_REBUILD]: 'countRebuild',
  [AnalysisWorkStage.GENERATION_SEAL]: 'generationSeal',
  [AnalysisWorkStage.PUBLICATION]: 'publication',
  [AnalysisWorkStage.RESULT_BUILDING]: 'resultBuilding',
  [AnalysisWorkStage.AUDIT]: 'audit',
  [AnalysisWorkStage.LOCATOR_FLUSH]: 'locatorFlush',
  [AnalysisWorkStage.COMPLETION]: 'completion',
} as const satisfies Record<Exclude<AnalysisWorkStage, AnalysisWorkStage.UNSPECIFIED>, AnalysisWorkProgress['stage']>;

const filePhases = {
  [FileExtractionPhase.PREPARING]: 'preparing',
  [FileExtractionPhase.COPYING]: 'copying',
  [FileExtractionPhase.FINALIZING]: 'finalizing',
  [FileExtractionPhase.COMPLETED]: 'completed',
  [FileExtractionPhase.COMPLETED_WITH_WARNING]: 'completedWithWarning',
  [FileExtractionPhase.FAILED]: 'failed',
} as const satisfies Record<
  Exclude<FileExtractionPhase, FileExtractionPhase.UNSPECIFIED>,
  FileExtractionProgress['phase']
>;

export function analysisProgress(value: WireExtraction): AnalysisExtractionProgress {
  return {
    ...value,
    phase: eventLabel(value.phase, phases),
    work: value.work ? { ...value.work, stage: eventLabel(value.work.stage, stages) } : undefined,
  };
}

export function fileProgress(value: WireFile): FileExtractionProgress {
  return { ...value, phase: eventLabel(value.phase, filePhases) };
}
