import type { HostMetrics, HostSettings, HostStatus, HostTool } from '@/gen/proto/meow/mcp/v1/management_pb';
import type { ApiErrorDto } from './common';

export interface JsonSchema {
  type: string;
  properties?: Record<string, JsonSchema>;
  required?: string[];
  items?: JsonSchema;
  description?: string;
}

export type McpHostSettings = Omit<HostSettings, '$typeName'>;

export type McpHostStatus = Omit<HostStatus, '$typeName' | 'settings'> & {
  settings: McpHostSettings;
};

export type McpHostTool = Omit<HostTool, '$typeName' | 'inputSchema' | 'outputSchema'> & {
  inputSchema: JsonSchema;
  outputSchema: JsonSchema;
};

export type McpHostToolCallResult =
  | { success: true; data: unknown; error?: never; errorDetails?: never }
  | { success: false; data?: never; error: string; errorDetails: ApiErrorDto };

export type McpHostMetrics = Omit<HostMetrics, '$typeName'>;
