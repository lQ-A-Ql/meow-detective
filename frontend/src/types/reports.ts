import type { MessageInitShape } from '@bufbuild/protobuf';
import type { ExportReportRequestSchema, SaveReportRequestSchema } from '@/gen/proto/meow/report/v1/report_pb';

export { ReportFormat, ReportStatus } from '@/gen/proto/meow/report/v1/report_pb';
export type { ReportHistoryItem, ReportScope } from '@/gen/proto/meow/report/v1/report_pb';
export type ExportReportRequest = MessageInitShape<typeof ExportReportRequestSchema>;
export type SaveReportRequest = MessageInitShape<typeof SaveReportRequestSchema>;
