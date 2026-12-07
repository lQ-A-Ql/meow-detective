import type { McpHostSettings } from '@/types/mcpHost';
import {
  CallHostToolRequestSchema,
  CallHostToolResponseSchema,
  GetHostStatusRequestSchema,
  HostStatusResponseSchema,
  ListHostToolsRequestSchema,
  ListHostToolsResponseSchema,
  SetHostSettingsRequestSchema,
} from '@/gen/proto/meow/mcp/v1/management_pb';
import { attributeInput } from './attributes-codec';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import { mcpStatus, mcpTool, mcpToolResult } from './mcp-codec';
import { protobufValue } from './protobuf';

export async function getMcpHostStatus() {
  return mcpStatus(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.mcp.GET_MCP_HOST_STATUS,
          GetHostStatusRequestSchema,
          {},
          HostStatusResponseSchema,
        )
      ).result,
    ),
  );
}

export async function listMcpHostTools() {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.mcp.LIST_MCP_HOST_TOOLS,
        ListHostToolsRequestSchema,
        {},
        ListHostToolsResponseSchema,
      )
    ).result,
  ).items.map(mcpTool);
}

export async function setMcpHostSettings(settings: McpHostSettings) {
  return mcpStatus(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.mcp.SET_MCP_HOST_SETTINGS,
          SetHostSettingsRequestSchema,
          { settings },
          HostStatusResponseSchema,
        )
      ).result,
    ),
  );
}

export async function callMcpHostTool(name: string, argumentsValue: unknown) {
  return mcpToolResult(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.mcp.CALL_MCP_HOST_TOOL,
          CallHostToolRequestSchema,
          { name, arguments: attributeInput(argumentsValue) },
          CallHostToolResponseSchema,
        )
      ).result,
    ),
  );
}
