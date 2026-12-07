import type {
  LogFilter,
  LogRecord,
  LogPage,
  LogWriter,
  LogSnapshot,
  ReadLogsRequest,
} from '@/gen/proto/meow/application/logs/v1/logs_pb';

export type ApplicationLogLevel = 'info' | 'warning' | 'error';
export type ApplicationLogDirection = 'latest' | 'forward' | 'backward';
export type ApplicationLogFilter = Omit<LogFilter, '$typeName' | '$unknown'>;
export type ApplicationLogRequest = Omit<ReadLogsRequest, '$typeName' | 'direction' | 'filter'> & {
  direction: ApplicationLogDirection;
  filter: ApplicationLogFilter;
};
export type ApplicationLogRecord = Omit<LogRecord, 'level'> & { level: ApplicationLogLevel };
export type ApplicationLogPage = Omit<LogPage, 'level' | 'records'> & {
  level: ApplicationLogLevel;
  records: ApplicationLogRecord[];
};
export type ApplicationLogWriter = LogWriter;
export type ApplicationLogSnapshot = Omit<LogSnapshot, 'pages' | 'writer'> & {
  pages: ApplicationLogPage[];
  writer: LogWriter;
};
