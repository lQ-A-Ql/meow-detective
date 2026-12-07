import type { HostStatus, HostTool, HostToolCallResult } from '@/gen/proto/meow/mcp/v1/management_pb';
import type { JsonSchema, McpHostStatus, McpHostTool, McpHostToolCallResult } from '@/types/mcpHost';
import { attributeValue } from './attributes-codec';
import { protobufError } from './protobuf';

export function mcpStatus(value: HostStatus): McpHostStatus {
  if (!value.settings) throw new Error('MCP host settings are required');
  return {
    settings: value.settings,
    running: value.running,
    endpoint: value.endpoint,
    lastError: value.lastError,
  };
}

export function mcpTool(value: HostTool): McpHostTool {
  if (!value.inputSchema || !value.outputSchema) throw new Error('MCP tool schemas are required');
  return {
    name: value.name,
    description: value.description,
    inputSchema: attributeValue(value.inputSchema) as JsonSchema,
    outputSchema: attributeValue(value.outputSchema) as JsonSchema,
    readOnly: value.readOnly,
    destructive: value.destructive,
  };
}

export function mcpToolResult(value: HostToolCallResult): McpHostToolCallResult {
  switch (value.outcome.case) {
    case 'value':
      return { success: true, data: attributeValue(value.outcome.value) };
    case 'metrics':
      return { success: true, data: value.outcome.value };
    case 'error': {
      const errorDetails = protobufError(value.outcome.value);
      return { success: false, error: errorDetails.message, errorDetails };
    }
    default:
      throw new Error('MCP tool response requires an outcome');
  }
}
