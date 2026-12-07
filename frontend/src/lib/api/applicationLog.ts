import { apiClient } from './client';
import { protobufValue } from './protobuf';
import { COMMANDS } from './commands';
import {
  GetLogRequestSchema,
  GetLogResponseSchema,
  ReadLogsRequestSchema,
  ReadLogsResponseSchema,
  ReopenLogWriterRequestSchema,
  ReopenLogWriterResponseSchema,
  LogDirection,
} from '@/gen/proto/meow/application/logs/v1/logs_pb';
import type { ApplicationLogRequest } from '@/types/applicationLog';
import { applicationLogRecord, applicationLogSnapshot } from './application-log-codec';

const directions = {
  latest: LogDirection.LATEST,
  forward: LogDirection.FORWARD,
  backward: LogDirection.BACKWARD,
};

export async function readApplicationLogs(request: ApplicationLogRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.applicationLog.READ,
    ReadLogsRequestSchema,
    { ...request, direction: directions[request.direction] },
    ReadLogsResponseSchema,
  );
  return applicationLogSnapshot(protobufValue(response.result));
}

export async function getApplicationLog(sessionId: string, sequence: bigint) {
  const response = await apiClient.requestProto(
    COMMANDS.applicationLog.GET,
    GetLogRequestSchema,
    { sessionId, sequence },
    GetLogResponseSchema,
  );
  return applicationLogRecord(protobufValue(response.result));
}

export async function reopenApplicationLogWriter() {
  const response = await apiClient.requestProto(
    COMMANDS.applicationLog.REOPEN,
    ReopenLogWriterRequestSchema,
    {},
    ReopenLogWriterResponseSchema,
  );
  return protobufValue(response.result);
}
