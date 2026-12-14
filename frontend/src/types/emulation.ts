import type { MessageInitShape } from '@bufbuild/protobuf';
import type {
  PrepareRequestSchema,
  BypassRequestSchema,
  SessionPartitionRequestSchema,
  LinuxBypassRequestSchema,
} from '@/gen/proto/meow/emulation/v1/emulation_pb';
export {
  SessionState as EmulationState,
  GuestPhase as EmulationGuestPhase,
  NetworkMode as EmulationNetworkMode,
  BootRoute as EmulationBootRoute,
  BypassAction as EmulationBypassAction,
  OsdataCleanupState as EmulationOsdataCleanupState,
  LinuxBypassStatus as EmulationLinuxBypassStatus,
  LinuxBypassMethod as EmulationLinuxBypassMethod,
  LinuxBypassBlocker as EmulationLinuxBypassBlocker,
  EfiFallbackStrategy as EmulationEfiFallbackStrategy,
  FsVolumeState as EmulationFsVolumeState,
  InstallPlatform as EmulationInstallPlatform,
} from '@/gen/proto/meow/emulation/v1/emulation_pb';
export type {
  Options as EmulationOptions,
  Install as EmulationInstall,
  DirectNtfsVolume,
  Preflight as EmulationPreflight,
  MediaPlan as EmulationMediaPlan,
  SessionStatus as EmulationSessionStatus,
  BypassAccount as EmulationBypassAccount,
  BypassResult as EmulationBypassResult,
  OsdataCleanupResult as EmulationOsdataCleanupResult,
  LinuxAccount as EmulationLinuxAccount,
  LinuxBypassResult as EmulationLinuxBypassResult,
  LinuxBypassInspection as EmulationLinuxBypassInspection,
  EfiFallbackResult as EmulationEfiFallbackResult,
  FsRepairItem as EmulationFsRepairItem,
  FsRepairResult as EmulationFsRepairResult,
} from '@/gen/proto/meow/emulation/v1/emulation_pb';
export type PrepareEmulationRequest = MessageInitShape<typeof PrepareRequestSchema>;
export type EmulationBypassApplyRequest = MessageInitShape<typeof BypassRequestSchema>;
export type EmulationOsdataCleanupRequest = MessageInitShape<typeof SessionPartitionRequestSchema>;
export type EmulationLinuxBypassRequest = MessageInitShape<typeof LinuxBypassRequestSchema>;
export type EmulationLinuxBypassInspectRequest = MessageInitShape<typeof SessionPartitionRequestSchema>;
