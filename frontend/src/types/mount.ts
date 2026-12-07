import type { MessageInitShape } from '@bufbuild/protobuf';
import type {
  MountStatus as Status,
  MountTarget,
  MountImageRequestSchema,
  MountPhysicalImageRequestSchema,
} from '@/gen/proto/meow/mount/v1/mount_pb';
export { MountMode, MountState } from '@/gen/proto/meow/mount/v1/mount_pb';
export type { MountTarget } from '@/gen/proto/meow/mount/v1/mount_pb';
export type MountStatus = Status & { target: MountTarget };
export type MountImageRequest = MessageInitShape<typeof MountImageRequestSchema>;
export type MountPhysicalImageRequest = MessageInitShape<typeof MountPhysicalImageRequestSchema>;
