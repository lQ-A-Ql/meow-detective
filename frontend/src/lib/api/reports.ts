import { COMMANDS } from './commands';
import { apiClient } from './client';
import type { ExportReportRequest, ReportHistoryItem, SaveReportRequest } from '@/types/models';
import {
  GetReportHistoryRequestSchema,
  GetReportHistoryResponseSchema,
  ExportReportRequestSchema,
  ExportReportResponseSchema,
  SaveReportRequestSchema,
  SaveReportResponseSchema,
  ReportFormat,
  ReportStatus,
} from '@/gen/proto/meow/report/v1/report_pb';
import { protobufValue } from './protobuf';

function reportItem(item: ReportHistoryItem): ReportHistoryItem {
  if (item.status === ReportStatus.UNSPECIFIED || !Object.values(ReportStatus).includes(item.status)) {
    throw new Error('Invalid report status');
  }
  if (
    !item.request ||
    item.request.format === ReportFormat.UNSPECIFIED ||
    !Object.values(ReportFormat).includes(item.request.format)
  ) {
    throw new Error('Invalid report format');
  }
  return item;
}

export async function getReportHistory(caseId: string): Promise<ReportHistoryItem[]> {
  const response = await apiClient.requestProto(
    COMMANDS.reports.GET_REPORT_HISTORY,
    GetReportHistoryRequestSchema,
    { caseId },
    GetReportHistoryResponseSchema,
  );
  return protobufValue(response.result).items.map(reportItem);
}

export async function exportReport(request: ExportReportRequest): Promise<ReportHistoryItem> {
  const response = await apiClient.requestProto(
    COMMANDS.reports.EXPORT_REPORT,
    ExportReportRequestSchema,
    request,
    ExportReportResponseSchema,
  );
  return reportItem(protobufValue(response.result));
}

export async function saveReport(request: SaveReportRequest): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.reports.SAVE_REPORT,
    SaveReportRequestSchema,
    request,
    SaveReportResponseSchema,
  );
  protobufValue(response.result);
}
