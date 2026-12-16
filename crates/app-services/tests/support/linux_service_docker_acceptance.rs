use domain::analysis_query::AnalysisExtractionProgressDto;
use domain::import::{ImportPhaseProgress, IndexCacheStatus, JobCancellation, PartialResult};
use domain::source_query::DataSourceSummary;
use import_core::native_catalog_service::ImportEventSink;
use persistence_source::SourceReadAccess;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Mutex, time::Instant};

#[derive(Default)]
pub struct ProgressSink {
    last: Mutex<Option<Instant>>,
}

impl ProgressSink {
    fn emit(&self, detail: &str) {
        let mut last = self.last.lock().unwrap();
        if last.is_none_or(|last| last.elapsed().as_secs() >= 2) {
            eprintln!("ACCEPTANCE_PROGRESS {detail}");
            *last = Some(Instant::now());
        }
    }
    pub fn analysis(&self, progress: &AnalysisExtractionProgressDto) {
        self.emit(&format!(
            "{:?} {}/{} {}",
            progress.phase,
            progress.processed_candidates,
            progress.total_candidates,
            progress.current_path.as_deref().unwrap_or("")
        ));
    }
}

impl ImportEventSink for ProgressSink {
    fn job_progress(&self, _: &str, _: u32, detail: &str) {
        self.emit(detail);
    }
    fn partition_progress(&self, _: &str, partition: &str, _: u32, _: u32, percent: u32) {
        self.emit(&format!("{partition} {percent}%"));
    }
    fn data_source_imported(&self, _: &str, _: &DataSourceSummary, _: &str) {}
    fn import_phase_progress(&self, progress: &ImportPhaseProgress) {
        self.emit(&progress.detail);
    }
    fn import_partial_result(&self, _: &PartialResult) {}
    fn cache_index_status(&self, _: &IndexCacheStatus) {}
    fn job_cancellation(&self, _: &JobCancellation) {}
}

pub fn write_json(path: &Path, value: &Value) {
    std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

pub fn artifact_digest(source: &(impl SourceReadAccess + ?Sized)) -> String {
    let mut rows = Vec::new();
    persistence_source::repositories::artifact_repo::ArtifactRepo::new(source)
        .visit_all_records(|record| {
            rows.push((
                record
                    .attrs
                    .get("extractor_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                record.source_object_id,
                serde_json::to_string(&record.attrs).unwrap(),
            ));
            Ok(())
        })
        .unwrap();
    rows.sort();
    let mut hash = Sha256::new();
    for row in rows {
        hash.update(serde_json::to_vec(&row).unwrap());
    }
    hex::encode(hash.finalize())
}

pub fn catalog(source: &(impl SourceReadAccess + ?Sized)) -> Value {
    let mut entries = Vec::new();
    persistence_source::repositories::file_repo::FileRepo::new(source)
        .visit_all(None, |entry| {
            entries.push(entry);
            Ok(())
        })
        .unwrap();
    let ids = entries
        .iter()
        .map(|entry| entry.id.0.as_str())
        .collect::<std::collections::HashSet<_>>();
    let rows = entries.len() as u64;
    let files = entries
        .iter()
        .filter(|entry| entry.entry_type == domain::EntryType::File)
        .count() as u64;
    let directories = entries
        .iter()
        .filter(|entry| entry.entry_type == domain::EntryType::Directory)
        .count() as u64;
    let orphans = entries
        .iter()
        .filter(|entry| {
            entry
                .parent_id
                .as_ref()
                .is_some_and(|parent| !ids.contains(parent.0.as_str()))
        })
        .count() as u64;
    assert!(files > 0 && directories > 0);
    assert_eq!(orphans, 0);
    json!({"rows":rows,"files":files,"directories":directories,"orphans":orphans})
}

pub fn process_counters() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS,
        };
        let mut counters = IO_COUNTERS::default();
        // SAFETY: the current-process handle is valid and the output pointer
        // references the correctly sized, initialized Windows ABI structure.
        assert_ne!(
            unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) },
            0
        );
        (counters.ReadTransferCount, counters.WriteTransferCount)
    }
    #[cfg(not(windows))]
    {
        (0, 0)
    }
}
