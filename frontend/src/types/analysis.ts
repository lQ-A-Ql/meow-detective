export type AnalysisParseStatus =
  'parsed' | 'partial' | 'notParsed' | 'unavailable' | 'candidateFound' | 'notFound' | 'failed';

export interface AnalysisProvenance {
  dataSourceId: string;
  artifactPath: string;
  parser: string;
  parsedAt: string;
  status: AnalysisParseStatus;
  warnings: string[];
}

export interface AnalysisFieldProvenance {
  field: string;
  valueName: string;
  keyPath: string;
  hivePath: string;
  parser: string;
}

export interface AnalysisSystemInfo {
  computerName?: string;
  osVersion?: string;
  buildNumber?: string;
  installDate?: string;
  registeredOwner?: string;
  organization?: string;
  productId?: string;
  networkAdapters: AnalysisNetworkAdapter[];
  bootHistory: AnalysisBootRecord[];
  timezone?: string;
  shutdownTime?: string;
  language?: string;
  status: AnalysisParseStatus;
  warnings: string[];
  provenance: AnalysisProvenance[];
  fieldProvenance: AnalysisFieldProvenance[];
}

export interface AnalysisNetworkAdapter {
  name: string;
  macAddress?: string;
  ipAddresses: string[];
  dhcpEnabled?: boolean;
  dhcpServer?: string;
}

export interface AnalysisBootRecord {
  timestamp: string;
  bootType: string;
  source: string;
  eventId?: number;
  recordId?: number;
  note?: string;
  details?: Record<string, string>;
  provenance: AnalysisProvenance;
}

export interface AnalysisFileClassification {
  category: string;
  files: AnalysisClassifiedFile[];
  fileCount: number;
  totalSize: number;
  status: AnalysisParseStatus;
  warnings: string[];
  provenance: AnalysisProvenance[];
}

export interface AnalysisClassifiedFile {
  fileId: string;
  path: string;
  name: string;
  size: number;
  fileType: string;
  magicDescription: string;
  provenance: AnalysisProvenance;
}

export interface EvidenceClassificationSummary {
  status: AnalysisParseStatus;
  categories: EvidenceCategory[];
  totals: EvidenceClassificationTotals;
  generatedAt: string;
  warnings: string[];
}

export interface EvidenceClassificationTotals {
  categoryCount: number;
  candidateFileCount: number;
  totalSize: number;
  artifactCount: number;
}

export interface EvidenceCategory {
  category: string;
  displayName: string;
  status: AnalysisParseStatus;
  fileCount: number;
  totalSize: number;
  artifactCount: number;
  confidence: number;
  sources: EvidenceSource[];
  warnings: string[];
  provenance: AnalysisProvenance[];
}

export interface EvidenceSource {
  fileId: string;
  path: string;
  size: number;
  evidenceKind: string;
  parser: string;
  status: AnalysisParseStatus;
  artifactCount: number;
  warnings: string[];
}

export interface PluginExtractionRequest {
  dataSourceId: string;
}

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

export type AnalysisWorkProgress = Omit<ProtoWorkProgress, '$typeName' | 'stage'> & {
  stage: AnalysisWorkStage;
};

export type AnalysisExtractionProgress = Omit<ProtoExtractionProgress, '$typeName' | 'phase' | 'work'> & {
  phase: AnalysisExtractionPhase;
  work?: AnalysisWorkProgress;
};

export interface AnalysisExtractionPageRequest {
  dataSourceId: string;
  offset?: number;
  limit?: number;
}

export interface EvtxEventPageRequest extends AnalysisExtractionPageRequest {
  view?: import('./eventLog').EvtxEventView;
}

export interface AnalysisExtractionRun {
  status: AnalysisParseStatus;
  scannedCount: number;
  checkpointHitCount: number;
  artifactCount: number;
  timelineEventCount: number;
  sections: AnalysisExtractionSectionRun[];
  generatedAt: string;
  warnings: string[];
  diagnosticCounts: AnalysisDiagnosticCounts;
}

export interface AnalysisDiagnosticCounts {
  capabilityLimits: number;
  corruptInputs: number;
  readFailures: number;
  recoveredInputs: number;
  emptyInputs: number;
}

export interface AnalysisExtractionSectionRun {
  key: string;
  label: string;
  status: AnalysisParseStatus;
  scannedCount: number;
  artifactCount: number;
  timelineEventCount: number;
  warnings: string[];
}

export interface AndroidDeviceInfo {
  status: AnalysisParseStatus;
  model?: string;
  manufacturer?: string;
  androidVersion?: string;
  sdkInt?: string;
  buildId?: string;
  buildFingerprint?: string;
  serialNumber?: string;
  androidId?: string;
  imei?: string;
  facts: AndroidDeviceFact[];
  warnings: string[];
}

export interface AndroidDeviceFact {
  field: string;
  value: string;
  confidence: string;
  sourceFileId: string;
  sourcePath: string;
  parser: string;
  warning?: string;
}

export interface AndroidPackageSummary {
  status: AnalysisParseStatus;
  totalCount: number;
  pageTotal: number;
  packages: AndroidPackage[];
  warnings: string[];
}

export interface AndroidPackage {
  packageName: string;
  appName?: string;
  versionCode?: string;
  installTime?: string;
  updateTime?: string;
  installer?: string;
  uid?: number;
  userId?: number;
  userState?: string;
  codePath?: string;
  sourceFileId: string;
  sourcePath: string;
  parser: string;
  iconDataUrl?: string;
  warning?: string;
}

export interface AndroidAnalysisRun {
  status: AnalysisParseStatus;
  scannedFileCount: number;
  deviceFactCount: number;
  packageCount: number;
  warnings: string[];
}

export type {
  ClassifiedFile as ClassifiedFileRow,
  ClassificationSubcategory,
  ClassificationGroup,
  FileClassificationBoard,
} from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import type {
  AnalysisExtractionProgress as ProtoExtractionProgress,
  AnalysisWorkProgress as ProtoWorkProgress,
} from '@/gen/proto/meow/events/analysis/v1/analysis_pb';
