use super::{EvidenceReadMetrics, EvidenceReader, ReaderInfo, ReaderResourceHold};

impl<R: EvidenceReader + ?Sized> EvidenceReader for Box<R> {
    fn bind_operation_trace(
        &mut self,
        sink: std::sync::Arc<dyn super::NativeReadTraceSink>,
    ) -> std::io::Result<bool> {
        (**self).bind_operation_trace(sink)
    }
    fn info(&self) -> &ReaderInfo {
        (**self).info()
    }
    fn validate_read_scope(&self) -> std::io::Result<()> {
        (**self).validate_read_scope()
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &std::sync::atomic::AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> std::io::Result<usize> {
        (**self).read_with_control(output, cancel, deadline_unix_ms)
    }
    fn read_metrics(&self) -> EvidenceReadMetrics {
        (**self).read_metrics()
    }
    fn configure_content_scan(&mut self) {
        (**self).configure_content_scan();
    }
    fn configure_fresh_read(&mut self) {
        (**self).configure_fresh_read();
    }
    fn preferred_read_granularity(&self) -> usize {
        (**self).preferred_read_granularity()
    }
    fn reserve_work(
        &self,
        bytes: u64,
    ) -> std::io::Result<Option<std::sync::Arc<dyn ReaderResourceHold>>> {
        (**self).reserve_work(bytes)
    }
}
