import { create } from 'zustand';
import {
  ANALYSIS_EXTRACTION_CATEGORIES,
  type AnalysisExtractionProgressInfo,
  type AnalysisTabKey,
  type AndroidAnalysisTabKey,
  type ExtractionCategory,
  type LinuxAnalysisTabKey,
} from '@/types/analysisUi';

function emptyProgress(): Omit<AnalysisExtractionProgressInfo, 'label'> {
  return {
    status: 'idle',
    scannedCount: 0n,
    artifactCount: 0n,
    timelineEventCount: 0n,
    warnings: [],
    totalCandidateCount: 0n,
    processedCandidateCount: 0n,
    structuredCandidateCount: 0n,
    unsupportedCandidateCount: 0n,
    textFallbackCandidateCount: 0n,
    warningCandidateCount: 0n,
    checkpointHitCount: 0n,
  };
}

function createDefaultProgress(): Record<ExtractionCategory, Omit<AnalysisExtractionProgressInfo, 'label'>> {
  return {
    Registry: emptyProgress(),
    BrowserHistory: emptyProgress(),
    Email: emptyProgress(),
    EventLogs: emptyProgress(),
    ProgramExecution: emptyProgress(),
    UserActivity: emptyProgress(),
    RecycleBin: emptyProgress(),
    Thumbnails: emptyProgress(),
    ResourceUsage: emptyProgress(),
    ImageMetadata: emptyProgress(),
    PluginArtifacts: emptyProgress(),
    LinuxArtifacts: emptyProgress(),
    LinuxJournal: emptyProgress(),
    LinuxLogin: emptyProgress(),
    LinuxCommands: emptyProgress(),
    LinuxPackages: emptyProgress(),
    LinuxCron: emptyProgress(),
    LinuxSudo: emptyProgress(),
    LinuxSystemConfig: emptyProgress(),
    LinuxWebServices: emptyProgress(),
    LinuxMysqlServices: emptyProgress(),
  };
}

type AnalysisState = {
  extractionProgress: Record<ExtractionCategory, Omit<AnalysisExtractionProgressInfo, 'label'>>;
  extractionRunning: boolean;
  progressExpanded: boolean;
  activeTab: AnalysisTabKey;
  activeLinuxTab: LinuxAnalysisTabKey;
  activeAndroidTab: AndroidAnalysisTabKey;
  selectedDataSourceId?: string;
  activePluginId?: string;

  setExtractionProgress: (progress: Record<ExtractionCategory, Omit<AnalysisExtractionProgressInfo, 'label'>>) => void;
  updateExtractionProgress: (
    category: ExtractionCategory,
    patch: Partial<Omit<AnalysisExtractionProgressInfo, 'label'>>,
  ) => void;
  resetExtractionProgress: () => void;
  setExtractionRunning: (running: boolean) => void;
  setProgressExpanded: (expanded: boolean) => void;
  setActiveTab: (tab: AnalysisTabKey) => void;
  setActiveLinuxTab: (tab: LinuxAnalysisTabKey) => void;
  setActiveAndroidTab: (tab: AndroidAnalysisTabKey) => void;
  setActivePluginId: (id?: string) => void;
  setSelectedDataSourceId: (id?: string) => void;
  reset: () => void;
};

const initialState: Omit<
  AnalysisState,
  | 'setExtractionProgress'
  | 'updateExtractionProgress'
  | 'resetExtractionProgress'
  | 'setExtractionRunning'
  | 'setProgressExpanded'
  | 'setActiveTab'
  | 'setActiveLinuxTab'
  | 'setActiveAndroidTab'
  | 'setActivePluginId'
  | 'setSelectedDataSourceId'
  | 'reset'
> = {
  extractionProgress: createDefaultProgress(),
  extractionRunning: false,
  progressExpanded: true,
  activeTab: 'system',
  activeLinuxTab: 'overview',
  activeAndroidTab: 'device',
  selectedDataSourceId: undefined,
  activePluginId: undefined,
};

export const useAnalysisStore = create<AnalysisState>((set) => ({
  ...initialState,

  setExtractionProgress: (progress) => set({ extractionProgress: progress }),

  updateExtractionProgress: (category, patch) =>
    set((state) => ({
      extractionProgress: {
        ...state.extractionProgress,
        [category]: { ...state.extractionProgress[category], ...patch },
      },
    })),

  resetExtractionProgress: () => set({ extractionProgress: createDefaultProgress() }),

  setExtractionRunning: (running) => set({ extractionRunning: running }),

  setProgressExpanded: (expanded) => set({ progressExpanded: expanded }),

  setActiveTab: (tab) => set({ activeTab: tab }),

  setActiveLinuxTab: (tab) => set({ activeLinuxTab: tab }),

  setActiveAndroidTab: (tab) => set({ activeAndroidTab: tab }),

  setActivePluginId: (id) => set({ activePluginId: id }),

  setSelectedDataSourceId: (id) => set({ selectedDataSourceId: id }),

  reset: () => set(initialState),
}));

export function labeledProgress(
  progress: Record<ExtractionCategory, Omit<AnalysisExtractionProgressInfo, 'label'>>,
  t: (key: string) => string,
): Record<ExtractionCategory, AnalysisExtractionProgressInfo> {
  const result = {} as Record<ExtractionCategory, AnalysisExtractionProgressInfo>;
  for (const category of ANALYSIS_EXTRACTION_CATEGORIES) {
    result[category] = {
      ...progress[category],
      label: t(`analysis.extraction.${category}`),
    };
  }
  return result;
}
