import { create, toJsonString } from '@bufbuild/protobuf';
import {
  LogLevel,
  LogRecordSchema,
  type LogRecord,
  type LogSnapshot,
} from '@/gen/proto/meow/application/logs/v1/logs_pb';
import type { ApplicationLogLevel, ApplicationLogRecord, ApplicationLogSnapshot } from '@/types/applicationLog';

const levels = { info: LogLevel.INFO, warning: LogLevel.WARNING, error: LogLevel.ERROR };

function level(value: LogLevel): ApplicationLogLevel {
  switch (value) {
    case LogLevel.INFO:
      return 'info';
    case LogLevel.WARNING:
      return 'warning';
    case LogLevel.ERROR:
      return 'error';
    default:
      throw new Error('Application log level is invalid');
  }
}

export function applicationLogRecord(value: LogRecord): ApplicationLogRecord {
  return { ...value, level: level(value.level) };
}

export function applicationLogSnapshot(value: LogSnapshot): ApplicationLogSnapshot {
  if (!value.writer) throw new Error('Application log writer is missing');
  return {
    ...value,
    writer: value.writer,
    pages: value.pages.map((page) => ({
      ...page,
      level: level(page.level),
      records: page.records.map(applicationLogRecord),
    })),
  };
}

export function applicationLogJson(value: ApplicationLogRecord) {
  return toJsonString(
    LogRecordSchema,
    create(LogRecordSchema, {
      ...value,
      level: levels[value.level],
    }),
    { prettySpaces: 2 },
  );
}
