import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import type * as Wire from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import type { RegistryRecovery } from './registryRecovery';
export * from './registryRecovery';

export type RegistryHiveView = 'base' | 'recovered';
export type RegistryHiveReadState = 'candidate' | 'readable' | 'locked' | 'unsupported' | 'corrupt';
export type RegistryItemReadState = 'readable' | 'deferred' | 'unsupported' | 'corrupt';
export type RegistryOverlaySource = 'base' | 'recovered' | 'merged';
export type RegistryValueDecodeStatus = 'decoded' | 'rawOnly' | 'partial';

export type RegistryBrowserSource = Omit<Wire.BrowserSource, '$typeName' | 'sourceRevision' | 'view'> & {
  sourceRevision: SourceRevisionRef;
  view: RegistryHiveView;
};
export type RegistryBrowserCoverage = Omit<Wire.Coverage, '$typeName' | 'status'> & {
  status: 'complete' | 'partial';
};
export type RegistryBrowserDiagnostic = Wire.Diagnostic;
export type RegistryHiveDescriptor = Omit<Wire.HiveDescriptor, '$typeName' | 'fileRef' | 'readState'> & {
  fileRef: EvidenceRef;
  readState: RegistryHiveReadState;
};
export type RegistryHiveListRequest = Omit<Wire.ListHivesRequest, '$typeName' | 'source'> & {
  source: SourceRevisionRef;
};
export type RegistryHivePage = Omit<Wire.HivePage, '$typeName' | 'sourceRevision' | 'hives' | 'coverage'> & {
  sourceRevision: SourceRevisionRef;
  hives: RegistryHiveDescriptor[];
  coverage: RegistryBrowserCoverage;
};
export type RegistryKeyMetadata = Omit<Wire.KeyMetadata, '$typeName' | 'readState' | 'overlaySource'> & {
  readState: RegistryItemReadState;
  overlaySource: RegistryOverlaySource;
};
export type RegistryHiveOpenRequest = Omit<Wire.OpenHiveRequest, '$typeName' | 'fileRef' | 'view'> & {
  fileRef: EvidenceRef;
  view: RegistryHiveView;
};
export type RegistryHiveSession = Omit<
  Wire.HiveSession,
  '$typeName' | 'fileRef' | 'source' | 'hive' | 'rootKey' | 'recovery'
> & {
  fileRef: EvidenceRef;
  source: RegistryBrowserSource;
  hive: RegistryHiveDescriptor;
  rootKey: RegistryKeyMetadata;
  recovery?: RegistryRecovery;
};
export type RegistryHiveCloseRequest = Omit<Wire.CloseHiveRequest, '$typeName'>;
export type RegistryKeyResolveRequest = Omit<Wire.ResolveKeyRequest, '$typeName'>;
export type RegistrySubkeysRequest = Omit<Wire.ListSubkeysRequest, '$typeName'>;
export type RegistrySubkeyPage = Omit<Wire.KeyPage, '$typeName' | 'keys' | 'coverage'> & {
  keys: RegistryKeyMetadata[];
  coverage: RegistryBrowserCoverage;
};
export type RegistryValueMetadata = Omit<
  Wire.ValueMetadata,
  '$typeName' | 'readState' | 'overlaySource' | 'dataOverlaySource'
> & {
  readState: RegistryItemReadState;
  overlaySource: RegistryOverlaySource;
  dataOverlaySource: RegistryOverlaySource;
};
export type RegistryValuesRequest = Omit<Wire.ListValuesRequest, '$typeName'>;
export type RegistryValuePage = Omit<Wire.ValuePage, '$typeName' | 'values' | 'coverage'> & {
  values: RegistryValueMetadata[];
  coverage: RegistryBrowserCoverage;
};
export type RegistryValueRangeRequest = Omit<Wire.ReadValueRangeRequest, '$typeName'>;
export type RegistryValueRange = Omit<Wire.ValueRange, '$typeName' | 'decodeStatus' | 'overlaySource'> & {
  decodeStatus: RegistryValueDecodeStatus;
  overlaySource: RegistryOverlaySource;
};
export type RegistrySearchHit = Omit<Wire.SearchHit, '$typeName' | 'overlaySource' | 'dataOverlaySource'> & {
  overlaySource: RegistryOverlaySource;
  dataOverlaySource: RegistryOverlaySource;
};
export type RegistrySearchPage = Omit<Wire.SearchPage, '$typeName' | 'hits'> & {
  hits: RegistrySearchHit[];
};
export type RegistrySearchLocation = Omit<Wire.SearchLocation, '$typeName' | 'key' | 'value'> & {
  key: RegistryKeyMetadata;
  value?: RegistryValueMetadata;
};
export type RegistrySearchLocateRequest = Omit<Wire.LocateSearchHitRequest, '$typeName'>;
