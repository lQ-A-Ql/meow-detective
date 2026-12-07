import type * as Wire from '@/gen/proto/meow/analysis/v1/registry_pb';
import type { Projected } from '@/lib/api/analysis-projection';

export interface RegistryBrowserValue {
  name: string;
  valueType: string;
  decoded: string;
  rawHex: string;
  cellOffset: number;
}
export interface RegistryBrowserKey {
  path: string;
  name: string;
  overlaySource: 'base' | 'recovered' | 'merged';
  overlayWarning?: string;
  cellOffset: number;
  lastWriteTime?: bigint;
  subkeyCount: number;
  valueCount: number;
  values: import('@/gen/proto/meow/preview/registry/v1/registry_pb').RegistryValue[];
  subkeys: string[];
}
export type RegistryExtractionSummary = Projected<Wire.RegistryExtractionSummary>;
export type RegistryValue = Projected<Wire.RegistryValue>;
export type SamUserAccount = Projected<Wire.SamUserAccount>;
export type RegistryHiveOverview = Projected<Wire.RegistryHiveOverview>;
export type UserAssistEntry = Projected<Wire.UserAssistEntry>;
export type NetworkProfileEntry = Projected<Wire.NetworkProfile>;
export type RegistryNetworkAdapter = Projected<Wire.RegistryNetworkAdapter>;
export type InstalledSoftware = Projected<Wire.InstalledSoftware>;
export type UsbDeviceHistory = Projected<Wire.UsbDeviceHistory>;
export type MountedDevice = Projected<Wire.MountedDevice>;
export type SystemService = Projected<Wire.SystemService>;
export type ShutdownTime = Projected<Wire.ShutdownTime>;
export type ShimCacheEntry = Projected<Wire.ShimCacheEntry>;
export type OpenSaveMruEntry = Projected<Wire.OpenSaveMruEntry>;
export type LastVisitedMruEntry = Projected<Wire.LastVisitedMruEntry>;
export type RunMruEntry = Projected<Wire.RunMruEntry>;
export type ShellbagEntry = Projected<Wire.ShellbagEntry>;
export type MuiCacheEntry = Projected<Wire.MuiCacheEntry>;
export type AmcacheApplicationEntry = Projected<Wire.AmcacheApplication>;
export type AmcacheApplicationFileEntry = Projected<Wire.AmcacheApplicationFile>;
export type AppCompatLayerEntry = Projected<Wire.AppCompatLayer>;
export type RegistryStructuredSummary = Projected<Wire.RegistryStructuredSummary>;
export type RegistryHardwareDevice = Projected<Wire.RegistryHardwareDevice>;
export type SecurityPolicyEntry = Projected<Wire.SecurityPolicy>;
export type LsaSecretEntry = Projected<Wire.LsaSecret>;
export type CachedCredentialEntry = Projected<Wire.CachedCredential>;
export type RegistryRunKey = Projected<Wire.RegistryRunKey>;
export type WinlogonConfig = Projected<Wire.WinlogonConfig>;
export type LsaPackage = Projected<Wire.LsaPackage>;
