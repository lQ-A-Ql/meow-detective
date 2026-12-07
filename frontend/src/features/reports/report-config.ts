import { ReportFormat, ReportStatus, type ReportScope } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { ReportScopeSchema } from '@/gen/proto/meow/report/v1/report_pb';

export const DEFAULT_REPORT_SCOPE: ReportScope = create(ReportScopeSchema, {
  operatingSystem: true,
  hardware: true,
  browsers: true,
  email: true,
});

export const REPORT_FORMATS = [
  { value: ReportFormat.HTML, name: 'html' },
  { value: ReportFormat.CSV, name: 'csv' },
  { value: ReportFormat.JSON, name: 'json' },
  { value: ReportFormat.MARKDOWN, name: 'markdown' },
] as const;
export const REPORT_SECTIONS = ['operatingSystem', 'hardware', 'browsers', 'email'] as const;

export const REPORT_ACTIONS: Partial<Record<ReportStatus, 'download' | 'retry' | null>> = {
  [ReportStatus.RUNNING]: null,
  [ReportStatus.COMPLETED]: 'download',
  [ReportStatus.FAILED]: 'retry',
  [ReportStatus.CANCELLED]: 'retry',
};

export const REPORT_STATUS_NAMES: Partial<Record<ReportStatus, string>> = {
  [ReportStatus.RUNNING]: 'running',
  [ReportStatus.COMPLETED]: 'completed',
  [ReportStatus.FAILED]: 'failed',
  [ReportStatus.CANCELLED]: 'cancelled',
};
