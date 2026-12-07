import type * as Common from '@/gen/proto/meow/analysis/v1/common_pb';
import type * as System from '@/gen/proto/meow/analysis/v1/system_pb';
import type { Projected, ParseStatusName } from '@/lib/api/analysis-projection';
import type {
  AnalysisExtractionProgress as ProtoExtractionProgress,
  AnalysisWorkProgress as ProtoWorkProgress,
} from '@/gen/proto/meow/events/analysis/v1/analysis_pb';

export type AnalysisParseStatus = ParseStatusName;
export type AnalysisProvenance = Projected<Common.Provenance>;
export type AnalysisFieldProvenance = Projected<Common.FieldProvenance>;
export type AnalysisSystemInfo = Projected<System.SystemInfo>;
export type AnalysisNetworkAdapter = Projected<System.NetworkAdapter>;
export type AnalysisBootRecord = Projected<System.BootRecord>;
export type EvidenceClassificationSummary = Projected<System.EvidenceClassificationSummary>;
export type EvidenceClassificationTotals = Projected<System.EvidenceClassificationTotals>;
export type EvidenceCategory = Projected<System.EvidenceCategory>;
export type EvidenceSource = Projected<System.EvidenceSource>;
export type PluginExtractionRequest = Omit<Common.SourceRequest, '$typeName' | '$unknown'>;
export type AnalysisExtractionRun = Projected<Common.ExtractionRun>;
export type AnalysisDiagnosticCounts = Projected<Common.DiagnosticCounts>;
export type AnalysisExtractionSectionRun = Projected<Common.ExtractionSectionRun>;
export type AnalysisExtractionPageRequest = Omit<
  Common.SourcePageRequest,
  '$typeName' | '$unknown' | 'offset' | 'limit'
> &
  Partial<Pick<Common.SourcePageRequest, 'offset' | 'limit'>>;
export type EvtxEventPageRequest = AnalysisExtractionPageRequest & { view?: import('./eventLog').EvtxEventView };
export type AnalysisExtractionPhase =
  'discovering' | 'preparing' | 'extracting' | 'persisting' | 'completed' | 'failed';
export type AnalysisWorkStage =
  | 'admission'
  | 'discovery'
  | 'checkpointValidation'
  | 'registryPreload'
  | 'browserPreload'
  | 'systemdPreload'
  | 'timezonePreload'
  | 'generationVerify'
  | 'generationClone'
  | 'replacementDelete'
  | 'processing'
  | 'countRebuild'
  | 'generationSeal'
  | 'publication'
  | 'resultBuilding'
  | 'audit'
  | 'locatorFlush'
  | 'completion';
export type AnalysisWorkProgress = Omit<ProtoWorkProgress, '$typeName' | 'stage'> & { stage: AnalysisWorkStage };
export type AnalysisExtractionProgress = Omit<ProtoExtractionProgress, '$typeName' | 'phase' | 'work'> & {
  phase: AnalysisExtractionPhase;
  work?: AnalysisWorkProgress;
};
export type AndroidDeviceInfo = Projected<System.AndroidDeviceInfo>;
export type AndroidDeviceFact = Projected<System.AndroidDeviceFact>;
export type AndroidPackageSummary = Projected<System.AndroidPackageSummary>;
export type AndroidPackage = Projected<System.AndroidPackage>;
export type {
  ClassifiedFile as ClassifiedFileRow,
  ClassificationSubcategory,
  ClassificationGroup,
  FileClassificationBoard,
} from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
