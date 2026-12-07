import type { EvidenceTask, EvidenceTaskRequest } from '@/types/evidenceTask';
import { fromJson, toJson, type JsonValue } from '@bufbuild/protobuf';
import { EvidenceTaskSchema } from '@/gen/proto/meow/tasks/v1/tasks_pb';
import { EvidenceTaskRequestSchema } from '@/gen/proto/meow/tasks/request/v1/request_pb';
import { evidenceTask, taskRequest } from '@/lib/api/evidence-task-codec';

const STORAGE_KEY = 'meow-detective.digest-task-owners.protobuf';
const MAX_OWNERS = 64;

export interface StoredDigestTaskOwner {
  caseId: string;
  contextKey: string;
  request: EvidenceTaskRequest;
  taskId: string;
  task?: EvidenceTask;
  updatedAt: number;
}

type StoredDigestTaskOwners = Record<string, StoredDigestTaskOwner>;

const ownerId = (caseId: string, contextKey: string) => JSON.stringify([caseId, contextKey]);

function storage(): Storage | undefined {
  return typeof window === 'undefined' ? undefined : window.localStorage;
}

function readOwners(target: Storage): StoredDigestTaskOwners {
  const raw = target.getItem(STORAGE_KEY);
  if (!raw) return {};
  const stored = JSON.parse(raw) as Record<
    string,
    Omit<StoredDigestTaskOwner, 'request' | 'task'> & { request: JsonValue; task?: JsonValue }
  >;
  return Object.fromEntries(
    Object.entries(stored).map(([key, owner]) => {
      const request = fromJson(EvidenceTaskRequestSchema, owner.request).task;
      if (!request.case) throw new Error('Stored task request has no kind');
      return [
        key,
        {
          ...owner,
          request: { kind: request.case, request: request.value } as EvidenceTaskRequest,
          task: owner.task ? evidenceTask(fromJson(EvidenceTaskSchema, owner.task)) : undefined,
        },
      ];
    }),
  );
}

export function readStoredDigestTaskOwner(caseId: string, contextKey: string): StoredDigestTaskOwner | undefined {
  const target = storage();
  return target ? readOwners(target)[ownerId(caseId, contextKey)] : undefined;
}

export function writeStoredDigestTaskOwner(owner: StoredDigestTaskOwner): void {
  if (owner.request.kind !== 'digest') return;
  const target = storage();
  if (!target) return;
  const owners = readOwners(target);
  owners[ownerId(owner.caseId, owner.contextKey)] = owner;
  const retained = Object.entries(owners)
    .sort((left, right) => right[1].updatedAt - left[1].updatedAt)
    .slice(0, MAX_OWNERS);
  target.setItem(
    STORAGE_KEY,
    JSON.stringify(
      Object.fromEntries(
        retained.map(([key, value]) => {
          const wire = value.task?.wire;
          return [
            key,
            {
              ...value,
              request: toJson(EvidenceTaskRequestSchema, taskRequest(value.request)),
              task: wire ? toJson(EvidenceTaskSchema, wire) : undefined,
            },
          ];
        }),
      ),
    ),
  );
}
