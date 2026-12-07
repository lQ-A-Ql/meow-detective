import { describe, expect, it } from 'vitest';
import { ErrorCategory } from '@/gen/proto/meow/common/v1/error_pb';
import {
  CallHostToolRequestSchema,
  CallHostToolResponseSchema,
  HostStatusResponseSchema,
} from '@/gen/proto/meow/mcp/v1/management_pb';
import { attributeInput, attributeValue } from '@/lib/api/attributes-codec';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';
import { mcpStatus, mcpToolResult } from '@/lib/api/mcp-codec';
import { formatMcpResult } from '@/features/mcp/tool-format';

describe('MCP host binary boundary', () => {
  it('preserves dynamic arguments and full integer ranges', () => {
    const expected = {
      unsigned: 18_446_744_073_709_551_615n,
      signed: -9_223_372_036_854_775_808n,
      items: [null, false, 1.25, { text: 'evidence' }],
    };
    const request = decodeProto(
      CallHostToolRequestSchema,
      encodeProto(CallHostToolRequestSchema, {
        name: 'forensics.read_file',
        arguments: attributeInput(expected),
      }),
    );
    expect(attributeValue(request.arguments!)).toEqual(expected);
    expect(() => attributeInput(Number.MAX_SAFE_INTEGER + 1)).toThrow(RangeError);
    expect(() => attributeInput(Infinity)).toThrow(RangeError);
  });

  it('retains absent settings as a protocol failure', () => {
    const response = decodeProto(
      HostStatusResponseSchema,
      encodeProto(HostStatusResponseSchema, { result: { case: 'value', value: { running: false } } }),
    );
    expect(() => mcpStatus(protobufValue(response.result))).toThrow('settings');
  });

  it('preserves an absent endpoint when the host has no active listener', () => {
    const response = decodeProto(
      HostStatusResponseSchema,
      encodeProto(HostStatusResponseSchema, {
        result: { case: 'value', value: { settings: { enabled: false }, running: false } },
      }),
    );
    const status = mcpStatus(protobufValue(response.result));
    expect(status.running).toBe(false);
    expect(status.endpoint).toBeUndefined();
  });

  it('keeps metrics counters as bigint and request counts as number', () => {
    const response = decodeProto(
      CallHostToolResponseSchema,
      encodeProto(CallHostToolResponseSchema, {
        result: {
          case: 'value',
          value: {
            outcome: {
              case: 'metrics',
              value: { activeRequests: 3, totalCalls: 18_446_744_073_709_551_615n },
            },
          },
        },
      }),
    );
    const result = mcpToolResult(protobufValue(response.result));
    expect(result.success).toBe(true);
    expect(result.data).toMatchObject({ activeRequests: 3, totalCalls: 18_446_744_073_709_551_615n });
    expect(formatMcpResult(result.data)).toContain('"18446744073709551615"');
  });

  it('projects typed tool failures without changing error classification', () => {
    const response = decodeProto(
      CallHostToolResponseSchema,
      encodeProto(CallHostToolResponseSchema, {
        result: {
          case: 'value',
          value: {
            outcome: {
              case: 'error',
              value: { code: 'CANCELLED', message: '读取已取消', category: ErrorCategory.CANCELLED, retryable: true },
            },
          },
        },
      }),
    );
    expect(mcpToolResult(protobufValue(response.result))).toEqual({
      success: false,
      error: '读取已取消',
      errorDetails: { code: 'CANCELLED', message: '读取已取消', category: 'cancelled', recoverable: true },
    });
  });
});
