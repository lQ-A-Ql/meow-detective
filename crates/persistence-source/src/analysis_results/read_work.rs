use std::cell::Cell;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnalysisResultReadWork {
    pub recorded_store_opens: u64,
    pub payload_reads: u64,
    pub payload_bytes: u64,
}

thread_local! {
    static WORK: Cell<AnalysisResultReadWork> = const { Cell::new(AnalysisResultReadWork {
        recorded_store_opens: 0,
        payload_reads: 0,
        payload_bytes: 0,
    }) };
}

#[cfg(feature = "test-fixtures")]
pub fn analysis_result_read_work() -> AnalysisResultReadWork {
    WORK.get()
}

pub(super) fn record_open() {
    let mut work = WORK.get();
    work.recorded_store_opens = work.recorded_store_opens.saturating_add(1);
    WORK.set(work);
}

pub(super) fn record_payload(bytes: usize) {
    let before = WORK.get();
    WORK.set(AnalysisResultReadWork {
        payload_reads: before.payload_reads.saturating_add(1),
        payload_bytes: before.payload_bytes.saturating_add(bytes as u64),
        ..before
    });
}
