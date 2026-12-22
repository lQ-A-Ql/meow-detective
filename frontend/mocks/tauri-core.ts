import { caseAndJobsHandlers } from './handlers/case-and-jobs';
import { filesAndPreviewHandlers } from './handlers/files-and-preview';
import { analysisAndDashboardHandlers } from './handlers/analysis-and-dashboard';
import { workbenchPagesHandlers } from './handlers/workbench-pages';
import type { MockHandler } from './proto-util';

// Second barrier for the "mocks must never ship" invariant: vite.config.ts refuses to
// build in mock mode, and if this module is ever bundled anyway, fail loudly rather
// than render fabricated case data as evidence.
if (import.meta.env.PROD) {
  throw new Error('Mock Tauri IPC must not be used in a production bundle; use pnpm dev:mock for visual review.');
}

/**
 * Browser stand-in for Tauri's IPC channel. Assigns a unique numeric id because
 * `src/lib/events/tauri-bridge.ts` forwards `channel.id` in `SubscribeEventsRequest`.
 */
export class Channel<T> {
  private static nextId = 1;
  readonly id = Channel.nextId++;
  onmessage: ((message: T) => void) | null = null;
}

const handlers: Record<string, MockHandler> = {
  ...caseAndJobsHandlers,
  ...filesAndPreviewHandlers,
  ...analysisAndDashboardHandlers,
  ...workbenchPagesHandlers,
};

/** Browser-only Protobuf Tauri command replacement. Aliased by Vite only in mock mode. */
export async function invoke<T>(command: string, payload?: unknown): Promise<T> {
  await Promise.resolve();
  const handler = handlers[command];
  if (!handler) {
    console.warn(`[mock] unhandled Tauri Protobuf command: ${command}`);
    throw new Error(`Unhandled mock command: ${command}`);
  }
  const bytes = payload instanceof Uint8Array ? payload : new Uint8Array();
  return handler(bytes) as T;
}
