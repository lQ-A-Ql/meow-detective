import type { EventFrame } from '@/gen/proto/meow/events/v1/events_pb';

type KebabCase<Value extends string> = Value extends `${infer First}${infer Rest}`
  ? `${First extends Lowercase<First> ? First : `-${Lowercase<First>}`}${KebabCase<Rest>}`
  : Value;

export type EventTopic = KebabCase<NonNullable<EventFrame['payload']['case']>>;

export interface EventEnvelope<T = unknown> {
  eventId: string;
  topic: EventTopic;
  ts: string;
  payload: T;
}
