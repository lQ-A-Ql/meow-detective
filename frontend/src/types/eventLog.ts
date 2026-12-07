import type * as Wire from '@/gen/proto/meow/analysis/v1/events_pb';
import type { Projected } from '@/lib/api/analysis-projection';
export type EvtxEventView = 'boot' | 'logon' | 'process' | 'account' | 'application';
export type EvtxBootEvent = Projected<Wire.EvtxBootEvent>;
export type EvtxSecurityEvent = Projected<Wire.EvtxSecurityEvent>;
export type EvtxApplicationEvent = Projected<Wire.EvtxApplicationEvent>;
export type EvtxEventSummary = Projected<Wire.EvtxEventSummary>;
