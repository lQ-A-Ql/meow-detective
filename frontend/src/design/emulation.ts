import {
  EmulationGuestPhase as GuestPhase,
  EmulationNetworkMode as NetworkMode,
  EmulationState as SessionState,
  EmulationLinuxBypassBlocker as LinuxBypassBlocker,
  EmulationLinuxBypassMethod as LinuxBypassMethod,
  EmulationBootRoute as BootRoute,
} from '@/types/emulation';
import { MountState } from '@/types/mount';

export const EMULATION_STATE_NAMES: Partial<Record<SessionState, string>> = {
  [SessionState.DESCRIPTOR_READY]: 'descriptorReady',
  [SessionState.RUNNING]: 'running',
  [SessionState.QUIESCING]: 'quiescing',
  [SessionState.RELEASED]: 'released',
  [SessionState.FAILED_CLEANUP_PENDING]: 'failedCleanupPending',
};
export const EMULATION_GUEST_PHASE_NAMES: Partial<Record<GuestPhase, string>> = {
  [GuestPhase.UNKNOWN]: 'unknown',
  [GuestPhase.BOOTING]: 'booting',
  [GuestPhase.FILESYSTEM_MOUNTED]: 'filesystemMounted',
};
export const EMULATION_BOOT_ROUTE_NAMES: Partial<Record<BootRoute, string>> = {
  [BootRoute.RECOVERY_MEDIA]: 'recoveryMedia',
  [BootRoute.DIRECT_SYSTEM]: 'directSystem',
};
export const EMULATION_NETWORK_MODES = [
  { value: NetworkMode.OFF, name: 'off' },
  { value: NetworkMode.HOST_ONLY, name: 'hostOnly' },
  { value: NetworkMode.NAT, name: 'nat' },
  { value: NetworkMode.BRIDGED, name: 'bridged' },
] as const;
export const MOUNT_STATE_NAMES: Partial<Record<MountState, string>> = {
  [MountState.PREPARING]: 'preparing',
  [MountState.MOUNTED]: 'mounted',
  [MountState.UNMOUNTING]: 'unmounting',
  [MountState.RELEASED]: 'released',
  [MountState.FAILED]: 'failed',
};
export const LINUX_BYPASS_BLOCKER_KEYS: Partial<Record<LinuxBypassBlocker, string>> = {
  [LinuxBypassBlocker.SHARED_EXTENTS]: 'emulationPage.bypassUnavailable.blockers.sharedExtents',
  [LinuxBypassBlocker.DIRTY_LOG]: 'emulationPage.bypassUnavailable.blockers.dirtyLog',
  [LinuxBypassBlocker.ENCRYPTED_VOLUME]: 'emulationPage.bypassUnavailable.blockers.encryptedVolume',
  [LinuxBypassBlocker.UNSUPPORTED_LAYOUT]: 'emulationPage.bypassUnavailable.blockers.unsupportedLayout',
  [LinuxBypassBlocker.ACCOUNT_NOT_FOUND]: 'emulationPage.bypassUnavailable.blockers.accountNotFound',
  [LinuxBypassBlocker.HASH_SCHEME_UNKNOWN]: 'emulationPage.bypassUnavailable.blockers.hashSchemeUnknown',
};
export const LINUX_BYPASS_METHOD_KEYS: Partial<Record<LinuxBypassMethod, string>> = {
  [LinuxBypassMethod.HOST_IN_PLACE]: 'emulationPage.bypassUnavailable.methods.hostInPlace',
  [LinuxBypassMethod.NONE]: 'emulationPage.bypassUnavailable.methods.none',
};
