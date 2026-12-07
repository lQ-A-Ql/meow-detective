import type { MessageInitShape } from '@bufbuild/protobuf';
import { PlanRunRequestSchema } from '@/gen/proto/meow/structure/submission/v1/submission_pb';
import {
  RunRequestSchema,
  CancelRunRequestSchema,
  RetryRunRequestSchema,
  RunReferenceResponseSchema,
} from '@/gen/proto/meow/structure/v1/run_pb';
import { RunSummaryResponseSchema, RunPageRequestSchema } from '@/gen/proto/meow/structure/query/v1/query_pb';
import { TargetPageResponseSchema } from '@/gen/proto/meow/structure/targets/v1/targets_pb';
import { ActivityPageResponseSchema } from '@/gen/proto/meow/structure/activities/v1/activities_pb';
import { EventPageResponseSchema } from '@/gen/proto/meow/structure/events/v1/events_pb';
import { ReceiptRequestSchema, ReceiptResponseSchema } from '@/gen/proto/meow/structure/receipts/v1/receipts_pb';
import { RunInputRequestSchema, RunInputResponseSchema } from '@/gen/proto/meow/structure/inputs/v1/inputs_pb';
import { protobufValue } from './protobuf';
import { summary, runReference } from './structure-codec';
import { targetPage, activityPage, eventPage } from './structure-page-codec';
import { apiClient } from './client';
import { COMMANDS } from './commands';

export async function planStructureRun(request: MessageInitShape<typeof PlanRunRequestSchema>) {
  return summary(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.PLAN,
          PlanRunRequestSchema,
          request,
          RunSummaryResponseSchema,
        )
      ).result,
    ),
  );
}

export async function startStructureRun(request: MessageInitShape<typeof RunRequestSchema>) {
  return runReference(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.START,
          RunRequestSchema,
          request,
          RunReferenceResponseSchema,
        )
      ).result,
    ),
  );
}

export async function cancelStructureRun(request: MessageInitShape<typeof CancelRunRequestSchema>) {
  return summary(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.CANCEL,
          CancelRunRequestSchema,
          request,
          RunSummaryResponseSchema,
        )
      ).result,
    ),
  );
}

export async function retryStructureRun(request: MessageInitShape<typeof RetryRunRequestSchema>) {
  return runReference(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.RETRY,
          RetryRunRequestSchema,
          request,
          RunReferenceResponseSchema,
        )
      ).result,
    ),
  );
}

export async function getStructureRun(request: MessageInitShape<typeof RunRequestSchema>) {
  return summary(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.GET_RUN,
          RunRequestSchema,
          request,
          RunSummaryResponseSchema,
        )
      ).result,
    ),
  );
}

export async function listStructureTargets(request: MessageInitShape<typeof RunPageRequestSchema>) {
  return targetPage(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.LIST_TARGETS,
          RunPageRequestSchema,
          request,
          TargetPageResponseSchema,
        )
      ).result,
    ),
  );
}

export async function listStructureActivities(request: MessageInitShape<typeof RunPageRequestSchema>) {
  return activityPage(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.LIST_ACTIVITIES,
          RunPageRequestSchema,
          request,
          ActivityPageResponseSchema,
        )
      ).result,
    ),
  );
}

export async function listStructureRunEvents(request: MessageInitShape<typeof RunPageRequestSchema>) {
  return eventPage(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.structureRuns.LIST_EVENTS,
          RunPageRequestSchema,
          request,
          EventPageResponseSchema,
        )
      ).result,
    ),
  );
}

export async function getStructureReceipt(request: MessageInitShape<typeof ReceiptRequestSchema>) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.structureRuns.GET_RECEIPT,
        ReceiptRequestSchema,
        request,
        ReceiptResponseSchema,
      )
    ).result,
  );
}

export async function getStructureRunInput(request: MessageInitShape<typeof RunInputRequestSchema>) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.structureRuns.GET_INPUT,
        RunInputRequestSchema,
        request,
        RunInputResponseSchema,
      )
    ).result,
  );
}
