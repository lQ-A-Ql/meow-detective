import { COMMANDS } from './commands';
import { apiClient } from './client';
import { protobufValue } from './protobuf';
import type { MountImageRequest, MountPhysicalImageRequest, MountStatus } from '@/types/models';
import {
  MountImageRequestSchema,
  MountPhysicalImageRequestSchema,
  MountRequestSchema,
  ListMountsRequestSchema,
  MountResponseSchema,
  ListMountsResponseSchema,
  UnmountResponseSchema,
  type MountStatus as Status,
} from '@/gen/proto/meow/mount/v1/mount_pb';

function status(value: Status): MountStatus {
  if (!value.target) throw new Error('Mount target is required');
  return { ...value, target: value.target };
}

export async function mountImage(request: MountImageRequest): Promise<MountStatus> {
  return status(
    protobufValue(
      (await apiClient.requestProto(COMMANDS.mount.MOUNT_IMAGE, MountImageRequestSchema, request, MountResponseSchema))
        .result,
    ),
  );
}
export async function mountPhysicalImage(request: MountPhysicalImageRequest): Promise<MountStatus> {
  return status(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.mount.MOUNT_PHYSICAL_IMAGE,
          MountPhysicalImageRequestSchema,
          request,
          MountResponseSchema,
        )
      ).result,
    ),
  );
}
export async function unmountImage(caseId: string, mountId: string): Promise<void> {
  protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.mount.UNMOUNT_IMAGE,
        MountRequestSchema,
        { caseId, mountId },
        UnmountResponseSchema,
      )
    ).result,
  );
}
export async function getMountStatus(caseId: string, mountId: string): Promise<MountStatus> {
  return status(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.mount.GET_MOUNT_STATUS,
          MountRequestSchema,
          { caseId, mountId },
          MountResponseSchema,
        )
      ).result,
    ),
  );
}
export async function listMounts(caseId: string): Promise<MountStatus[]> {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.mount.LIST_MOUNTS,
        ListMountsRequestSchema,
        { caseId },
        ListMountsResponseSchema,
      )
    ).result,
  ).items.map(status);
}
