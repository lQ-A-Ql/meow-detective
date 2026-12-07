use domain::source_query::DataSourceSummary;
use import_core::import_pipeline::ImportEventSink;
use transport::dto::{
    ImportPhaseProgressDto, IndexCacheStatusDto, JobCancellationDto, PartialResultDto,
};

pub fn init() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .with_env_filter(
                "warn,analysis_core=info,source_kernel::resource_budget=debug,evidence_access=info,source_reconstruction=info,import_core=info",
            )
            .try_init()
            .expect("sample tracing");
    });
}

pub fn timed_stage<T>(name: &str, action: impl FnOnce() -> T) -> T {
    let started = std::time::Instant::now();
    eprintln!("[k8s-import][stage] state=started name={name}");
    let value = action();
    eprintln!(
        "[k8s-import][stage] state=completed name={name} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    value
}

pub struct KubernetesImportLogSink;
impl ImportEventSink for KubernetesImportLogSink {
    fn job_progress(&self, job_id: &str, progress: u32, detail: &str) {
        eprintln!("[k8s-import][job] job_id={job_id} progress={progress} detail={detail}");
    }
    fn partition_progress(
        &self,
        job_id: &str,
        current: &str,
        completed: u32,
        total: u32,
        percent: u32,
    ) {
        eprintln!("[k8s-import][partition] job_id={job_id} current={current} completed={completed} total={total} percent={percent}");
    }
    fn data_source_imported(&self, _: &str, source: &DataSourceSummary, _: &str) {
        eprintln!(
            "[k8s-import][source-ready] source_id={} files={:?}",
            source.id, source.file_count
        );
    }
    fn import_phase_progress(&self, value: &ImportPhaseProgressDto) {
        log("phase", value);
    }
    fn import_partial_result(&self, value: &PartialResultDto) {
        log("partial", value);
    }
    fn cache_index_status(&self, value: &IndexCacheStatusDto) {
        log("cache", value);
    }
    fn job_cancellation(&self, value: &JobCancellationDto) {
        log("cancellation", value);
    }
}

fn log(kind: &str, value: &impl serde::Serialize) {
    eprintln!(
        "[k8s-import][{kind}] {}",
        serde_json::to_string(value).expect("serialize event")
    );
}
