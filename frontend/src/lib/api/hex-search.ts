import type { HexSearchFileRequest, HexSearchRequest, HexSearchStatus } from '@/types/models';
import {
  CancelSearchResponseSchema,
  SearchFileRequestSchema,
  SearchMode,
  SearchStatusResponseSchema,
  StartSearchRequestSchema,
  StartSearchResponseSchema,
} from '@/gen/proto/meow/preview/hex/v1/hex_pb';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import * as previewCodec from './preview-codec';
import { protobufValue } from './protobuf';

export async function startHexSearch(request: HexSearchRequest): Promise<HexSearchStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.files.START_HEX_SEARCH,
    StartSearchRequestSchema,
    {
      fileRef: request.fileRef,
      mode: request.mode === 'hex' ? SearchMode.HEX : SearchMode.ASCII,
      pattern: request.pattern,
      maxMatches: request.maxMatches,
    },
    StartSearchResponseSchema,
  );
  return previewCodec.hexSearchStatus(protobufValue(response.result));
}

export async function getHexSearchStatus(request: HexSearchFileRequest): Promise<HexSearchStatus | null> {
  const response = await apiClient.requestProto(
    COMMANDS.files.GET_HEX_SEARCH_STATUS,
    SearchFileRequestSchema,
    { fileRef: request.fileRef },
    SearchStatusResponseSchema,
  );
  const status = protobufValue(response.result).status;
  return status ? previewCodec.hexSearchStatus(status) : null;
}

export async function cancelHexSearch(request: HexSearchFileRequest): Promise<boolean> {
  const response = await apiClient.requestProto(
    COMMANDS.files.CANCEL_HEX_SEARCH,
    SearchFileRequestSchema,
    { fileRef: request.fileRef },
    CancelSearchResponseSchema,
  );
  return protobufValue(response.result).cancelled;
}
