import type {
  RegistryHiveCloseRequest,
  RegistryHiveListRequest,
  RegistryHiveOpenRequest,
  RegistryHivePage,
  RegistryHiveSession,
  RegistryKeyMetadata,
  RegistryKeyResolveRequest,
  RegistrySubkeyPage,
  RegistrySubkeysRequest,
  RegistryValuePage,
  RegistryValueRange,
  RegistryValueRangeRequest,
  RegistryValuesRequest,
  RegistrySearchPage,
  RegistrySearchLocation,
  RegistrySearchLocateRequest,
} from '@/types/registryBrowser';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import {
  CloseHiveRequestSchema,
  CloseHiveResponseSchema,
  HiveView,
  ListHivesRequestSchema,
  ListHivesResponseSchema,
  ListSubkeysRequestSchema,
  ListSubkeysResponseSchema,
  ListValuesRequestSchema,
  ListValuesResponseSchema,
  LocateSearchHitRequestSchema,
  LocateSearchHitResponseSchema,
  OpenHiveRequestSchema,
  OpenHiveResponseSchema,
  ReadValueRangeRequestSchema,
  ReadValueRangeResponseSchema,
  ResolveKeyRequestSchema,
  ResolveKeyResponseSchema,
  SearchHiveRequestSchema,
  SearchHiveResponseSchema,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { protobufValue } from './protobuf';
import {
  hivePage,
  hiveSession,
  key as keyMetadata,
  keyPage,
  searchLocation,
  searchPage,
  valuePage,
  valueRange,
} from './registry-browser-codec';

/** Read-only registry browsing client contract. */
export interface RegistryBrowserClient {
  listHives: (request: RegistryHiveListRequest) => Promise<RegistryHivePage>;
  openHive: (request: RegistryHiveOpenRequest) => Promise<RegistryHiveSession>;
  resolveKey: (request: RegistryKeyResolveRequest) => Promise<RegistryKeyMetadata>;
  listSubkeys: (request: RegistrySubkeysRequest) => Promise<RegistrySubkeyPage>;
  listValues: (request: RegistryValuesRequest) => Promise<RegistryValuePage>;
  readValueRange: (request: RegistryValueRangeRequest) => Promise<RegistryValueRange>;
  closeHive: (request: RegistryHiveCloseRequest) => Promise<boolean>;
  searchHive: (request: { caseId: string; sessionId: string; query: string }) => Promise<RegistrySearchPage>;
  locateSearchHit: (request: RegistrySearchLocateRequest) => Promise<RegistrySearchLocation>;
}

export const registryBrowserClient: RegistryBrowserClient = {
  listHives: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.LIST_HIVES,
      ListHivesRequestSchema,
      {
        caseId: request.caseId,
        source: request.source,
        limit: request.limit,
        cursor: request.cursor,
      },
      ListHivesResponseSchema,
    );
    return hivePage(protobufValue(response.result));
  },
  openHive: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.OPEN_HIVE,
      OpenHiveRequestSchema,
      {
        caseId: request.caseId,
        fileRef: request.fileRef,
        view: hiveView(request.view),
      },
      OpenHiveResponseSchema,
    );
    return hiveSession(protobufValue(response.result));
  },
  resolveKey: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.RESOLVE_KEY,
      ResolveKeyRequestSchema,
      request,
      ResolveKeyResponseSchema,
    );
    return keyMetadata(protobufValue(response.result));
  },
  listSubkeys: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.LIST_SUBKEYS,
      ListSubkeysRequestSchema,
      request,
      ListSubkeysResponseSchema,
    );
    return keyPage(protobufValue(response.result));
  },
  listValues: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.LIST_VALUES,
      ListValuesRequestSchema,
      request,
      ListValuesResponseSchema,
    );
    return valuePage(protobufValue(response.result));
  },
  readValueRange: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.READ_VALUE_RANGE,
      ReadValueRangeRequestSchema,
      request,
      ReadValueRangeResponseSchema,
    );
    return valueRange(protobufValue(response.result));
  },
  closeHive: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.CLOSE_HIVE,
      CloseHiveRequestSchema,
      request,
      CloseHiveResponseSchema,
    );
    return protobufValue(response.result);
  },
  searchHive: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.SEARCH_HIVE,
      SearchHiveRequestSchema,
      request,
      SearchHiveResponseSchema,
    );
    return searchPage(protobufValue(response.result));
  },
  locateSearchHit: async (request) => {
    const response = await apiClient.requestProto(
      COMMANDS.registryBrowser.LOCATE_SEARCH_HIT,
      LocateSearchHitRequestSchema,
      request,
      LocateSearchHitResponseSchema,
    );
    return searchLocation(protobufValue(response.result));
  },
};

function hiveView(value: RegistryHiveOpenRequest['view']): HiveView {
  switch (value) {
    case 'base':
      return HiveView.BASE;
    case 'recovered':
      return HiveView.RECOVERED;
    default:
      throw new Error('Registry hive view is invalid');
  }
}
