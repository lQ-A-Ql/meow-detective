import { invoke } from '@tauri-apps/api/core';
import type { DescMessage, MessageInitShape, MessageShape } from '@bufbuild/protobuf';
export { Channel } from '@tauri-apps/api/core';
import i18n from '@/i18n';
import { ApiErrorDto } from '@/types/models';
import { isApiErrorDto } from '@/lib/errors';
import { decodeProto, encodeProto } from './protobuf';

function toApiError(error: unknown, fallbackCode: string): ApiErrorDto {
  if (isApiErrorDto(error)) {
    return error;
  }

  if (typeof error === 'string') {
    return {
      code: fallbackCode,
      message: error,
      category: 'internal',
      recoverable: true,
    };
  }

  if (error instanceof Error) {
    return {
      code: fallbackCode,
      message: error.message,
      category: 'internal',
      recoverable: true,
    };
  }

  return {
    code: fallbackCode,
    message: i18n.t('common.errors.unknownApi'),
    category: 'internal',
    details: error,
    recoverable: true,
  };
}

async function invokeTauriCommand<T>(command: string, payload?: Record<string, unknown> | Uint8Array): Promise<T> {
  return invoke<T>(command, payload);
}

class ApiClient {
  async requestProto<Input extends DescMessage, Output extends DescMessage>(
    command: string,
    inputSchema: Input,
    input: MessageInitShape<Input>,
    outputSchema: Output,
  ): Promise<MessageShape<Output>> {
    try {
      const payload = encodeProto(inputSchema, input);
      const response = await invokeTauriCommand<ArrayBuffer>(command, payload);
      return decodeProto(outputSchema, new Uint8Array(response));
    } catch (error) {
      throw toApiError(error, `COMMAND_${command.toUpperCase()}_FAILED`);
    }
  }

  async request<T>(command: string, payload?: Record<string, unknown>) {
    try {
      return await invokeTauriCommand<T>(command, payload);
    } catch (error) {
      throw toApiError(error, `COMMAND_${command.toUpperCase()}_FAILED`);
    }
  }
}

export const apiClient = new ApiClient();
