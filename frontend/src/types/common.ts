export interface ApiErrorDto {
  code: string;
  message: string;
  category?: ErrorCategory;
  details?: unknown;
  recoverable?: boolean;
  suggestion?: string;
}

export type ErrorCategory =
  'validation' | 'unsupported' | 'io' | 'parser' | 'security' | 'external' | 'timeout' | 'cancelled' | 'internal';

export type AppSettings = Omit<
  import('@/gen/proto/meow/application/settings/v1/settings_pb').AppSettings,
  '$typeName' | 'importAnalysisMode' | 'resourceProfile' | 'activeResourcePolicy'
> & {
  importAnalysisMode: import('@/lib/settings').ImportAnalysisMode;
  resourceProfile: import('@/lib/settings').ResourceProfile;
  activeResourcePolicy?: {
    profile: import('@/lib/settings').ResourceProfile;
    rootBytes: bigint;
    residentTargetBytes: bigint;
  };
};
