import { EventEnvelope, EventTopic } from '@/types/models';

type EventListener<T = unknown> = (event: EventEnvelope<T>) => void;

class EventBus {
  private eventListeners: Partial<Record<EventTopic, Set<EventListener>>> = {};

  subscribeEvent<T = unknown>(topic: EventTopic, listener: EventListener<T>) {
    const set = (this.eventListeners[topic] ??= new Set()) as Set<EventListener<T>>;
    set.add(listener);
    return () => set.delete(listener as EventListener);
  }

  publishEvent<T>(event: EventEnvelope<T>) {
    const set = this.eventListeners[event.topic] as Set<EventListener<T>> | undefined;
    set?.forEach((listener) => listener(event));
  }
}

export const eventBus = new EventBus();
