import {
  EventFrameSchema,
  SubscribeEventsRequestSchema,
  SubscribeEventsResponseSchema,
  UnsubscribeEventsRequestSchema,
  UnsubscribeEventsResponseSchema,
} from '@/gen/proto/meow/events/v1/events_pb';
import { apiClient, Channel } from '@/lib/api/client';
import { COMMANDS } from '@/lib/api/commands';
import { decodeProto, protobufValue } from '@/lib/api/protobuf';
import { eventBus } from './bus';
import { applicationEvent } from './event-codec';

interface Subscription {
  ready: Promise<string>;
}

let subscription: Subscription | undefined;

export async function startTauriEventBridge(): Promise<void> {
  if (subscription) {
    await subscription.ready;
    return;
  }
  const channel = new Channel<ArrayBuffer>();
  const owner: Subscription = {
    ready: apiClient
      .requestProto(
        COMMANDS.events.SUBSCRIBE,
        SubscribeEventsRequestSchema,
        { channelId: channel.id },
        SubscribeEventsResponseSchema,
      )
      .then((response) => protobufValue(response.result).subscriptionId),
  };
  channel.onmessage = (bytes) => {
    if (subscription === owner) {
      try {
        eventBus.publishEvent(applicationEvent(decodeProto(EventFrameSchema, new Uint8Array(bytes))));
      } catch (error) {
        void stopTauriEventBridge().catch((releaseError: unknown) => {
          queueMicrotask(() => {
            throw releaseError;
          });
        });
        queueMicrotask(() => {
          throw error;
        });
      }
    }
  };
  subscription = owner;
  try {
    await owner.ready;
    if (subscription === owner) window.dispatchEvent(new Event('structure-events-ready'));
  } catch (error) {
    if (subscription === owner) subscription = undefined;
    throw error;
  }
}

export async function stopTauriEventBridge(): Promise<void> {
  const owner = subscription;
  if (!owner) return;
  subscription = undefined;
  const subscriptionId = await owner.ready;
  const response = await apiClient.requestProto(
    COMMANDS.events.UNSUBSCRIBE,
    UnsubscribeEventsRequestSchema,
    { subscriptionId },
    UnsubscribeEventsResponseSchema,
  );
  protobufValue(response.result);
}

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    void stopTauriEventBridge();
  });
}
