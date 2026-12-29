//! Targeted Windows EVTX extraction for analysis views.

pub mod error;
pub mod parser;

pub use error::EvtxBootError;
pub use parser::{
    extract_boot_shutdown_events, extract_boot_shutdown_events_from_json_records,
    extract_structured_events, visit_structured_events_from_read_seek, EvtxApplicationEvent,
    EvtxApplicationEventKind, EvtxBootEvent, EvtxBootEventKind, EvtxBootExtraction,
    EvtxSecurityEvent, EvtxSecurityEventKind, EvtxStructuredEvent, EvtxStructuredExtraction,
    EvtxVisitError, EvtxVisitSummary, MAX_EVTX_ANALYSIS_BYTES,
};
