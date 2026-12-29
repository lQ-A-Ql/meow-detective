use std::{
    io::Read,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use domain::DataSourceId;
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service::{
    self, FileExtractionProgressPhase, FileExtractionProgressUpdate,
};
use persistence_source::SourceReadAccess;
use persistence_sqlite::CaseReadAccess;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const ENABLE_ENV: &str = "FORENSICS_E01_EXTRACTION_BENCHMARK_ONLY";
const MIN_BYTES_ENV: &str = "FORENSICS_E01_EXTRACTION_BENCHMARK_MIN_BYTES";
const MAX_BYTES_ENV: &str = "FORENSICS_E01_EXTRACTION_BENCHMARK_MAX_BYTES";
const REQUIRE_BITLOCKER_ENV: &str = "FORENSICS_E01_EXTRACTION_BENCHMARK_REQUIRE_BITLOCKER";
const DEFAULT_MIN_BYTES: u64 = 128 * 1024 * 1024;
const DEFAULT_MAX_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) struct Context<'a, C: CaseReadAccess + ?Sized, S: SourceReadAccess + ?Sized> {
    pub(crate) case_conn: &'a C,
    pub(crate) case_root: &'a Path,
    pub(crate) case_id: &'a domain::CaseId,
    pub(crate) data_source_id: &'a DataSourceId,
    pub(crate) source_conn: &'a S,
    pub(crate) bitlocker_runtime: &'a Arc<BitLockerUnlockRegistry>,
    pub(crate) env_name: &'a str,
}

#[derive(Debug)]
struct Candidate {
    local_id: String,
    path: String,
    size: u64,
    partition_index: u32,
    bitlocker: bool,
}

struct Config {
    min_bytes: u64,
    max_bytes: u64,
    require_bitlocker: bool,
}

pub(crate) fn is_enabled() -> bool {
    env_bool(ENABLE_ENV)
}

pub(crate) fn run(
    context: Context<'_, impl CaseReadAccess + ?Sized, impl SourceReadAccess + ?Sized>,
) -> persistence_sqlite::DbResult<()> {
    let config = Config::from_env()?;
    let candidates = candidates(context.source_conn, context.data_source_id, &config)?;
    let export_root = TempDir::new()?;
    let mut failures = Vec::new();

    for (ordinal, candidate) in candidates.into_iter().enumerate() {
        let global_id = persistence_source::control::GlobalFileId::new(
            context.data_source_id.clone(),
            domain::FileEntryId(candidate.local_id.clone()),
        )
        .encode()
        .0;
        if preview_candidate(&context, &global_id).is_err() {
            failures.push(format!("{}: preview failed", candidate.path));
            continue;
        }

        let destination = export_root.path().join(format!("candidate-{ordinal}.bin"));
        match measure_candidate(&context, &global_id, &candidate, &destination) {
            Ok(()) => return Ok(()),
            Err(error) => failures.push(format!("{}: {error}", candidate.path)),
        }
    }

    Err(persistence_sqlite::DbError::System(format!(
        "{}: no regular file in {}-{} bytes completed the extraction benchmark; first failures: {}",
        context.env_name,
        config.min_bytes,
        config.max_bytes,
        failures.into_iter().take(5).collect::<Vec<_>>().join(" | ")
    )))
}

impl Config {
    fn from_env() -> persistence_sqlite::DbResult<Self> {
        let min_bytes = env_u64(MIN_BYTES_ENV, DEFAULT_MIN_BYTES)?;
        let max_bytes = env_u64(MAX_BYTES_ENV, DEFAULT_MAX_BYTES)?;
        if min_bytes == 0 || min_bytes > max_bytes {
            return Err(persistence_sqlite::DbError::System(format!(
                "invalid extraction benchmark bounds: min={min_bytes} max={max_bytes}"
            )));
        }
        Ok(Self {
            min_bytes,
            max_bytes,
            require_bitlocker: env_bool(REQUIRE_BITLOCKER_ENV),
        })
    }
}

fn env_u64(name: &str, default: u64) -> persistence_sqlite::DbResult<u64> {
    let Some(value) = std::env::var(name).ok() else {
        return Ok(default);
    };
    value.trim().parse::<u64>().map_err(|error| {
        persistence_sqlite::DbError::System(format!(
            "invalid {name} extraction benchmark value: {error}"
        ))
    })
}

fn env_bool(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|value| matches!(value.trim(), "1" | "true" | "TRUE" | "yes" | "YES"))
}

fn preview_candidate(
    context: &Context<'_, impl CaseReadAccess + ?Sized, impl SourceReadAccess + ?Sized>,
    global_id: &str,
) -> Result<(), String> {
    let preview_runtime = file_service::PreviewRuntimeRegistry::default();
    let file_ref = file_service::get_file_metadata_for_case(
        context.case_conn,
        context.case_root,
        context.case_id,
        global_id,
    )
    .map_err(|error| error.to_string())?
    .evidence_ref;
    let session = file_service::open_preview_session_for_case_with_bitlocker(
        context.bitlocker_runtime,
        &preview_runtime,
        context.case_conn,
        context.case_root,
        context.case_id,
        &file_ref,
    )
    .map_err(|error| error.to_string())?;
    let request = domain::evidence_io::FileRangeRequest {
        handle_id: session.handle_id,
        offset: 0,
        length: 4_096,
    };
    file_service::read_bound_preview_session_range_for_case(
        &preview_runtime,
        context.case_id,
        &request,
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn candidates(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &DataSourceId,
    config: &Config,
) -> persistence_sqlite::DbResult<Vec<Candidate>> {
    if config.require_bitlocker {
        return Ok(Vec::new());
    }
    let repo = persistence_source::repositories::FileRepo::new(source_conn);
    let mut candidates = Vec::new();
    repo.visit_all(Some(&data_source_id.0), |file| {
        if file.entry_type != domain::EntryType::File || file.encrypted {
            return Ok(());
        }
        let Some(size) = file
            .size
            .filter(|size| (config.min_bytes..=config.max_bytes).contains(size))
        else {
            return Ok(());
        };
        let Some(partition_index) = repo.find_partition_index_by_id(&file.id)? else {
            return Ok(());
        };
        candidates.push(Candidate {
            local_id: file.id.0,
            path: file.path,
            size,
            partition_index: partition_index as u32,
            bitlocker: false,
        });
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.size));
        candidates.truncate(64);
        Ok(())
    })?;
    Ok(candidates)
}

fn measure_candidate(
    context: &Context<'_, impl CaseReadAccess + ?Sized, impl SourceReadAccess + ?Sized>,
    global_id: &str,
    candidate: &Candidate,
    destination: &Path,
) -> Result<(), String> {
    let rss_before_mb = import_core::processing::current_rss_mb();
    let peak_rss_before_mb = import_core::processing::peak_rss_mb();
    let started = Instant::now();
    let mut copying_started = None;
    let mut finalizing_started = None;
    let mut progress_events = 0_u64;
    let mut last_bytes_written = 0_u64;
    let mut progress = |update: FileExtractionProgressUpdate| {
        progress_events = progress_events.saturating_add(1);
        last_bytes_written = update.bytes_written;
        match update.phase {
            FileExtractionProgressPhase::Copying => {
                copying_started.get_or_insert_with(Instant::now);
            }
            FileExtractionProgressPhase::Finalizing => {
                finalizing_started.get_or_insert_with(Instant::now);
            }
        }
    };
    let result = file_service::extract_file_to_destination_for_case_with_bitlocker_and_progress(
        context.bitlocker_runtime,
        file_service::CaseFileExtractionRequest {
            case_conn: context.case_conn,
            case_root: context.case_root,
            case_id: context.case_id,
            file_ref: &file_service::get_file_metadata_for_case(
                context.case_conn,
                context.case_root,
                context.case_id,
                global_id,
            )
            .expect("read export reference")
            .evidence_ref,
            destination_path: destination,
            overwrite: false,
            destination_scope: file_service::FileExtractionDestinationScope::External,
        },
        &mut progress,
    )
    .map_err(|error| error.to_string())?;
    let completed = Instant::now();
    let rss_after_mb = import_core::processing::current_rss_mb();
    let peak_rss_after_mb = import_core::processing::peak_rss_mb();
    let copying_started = copying_started.ok_or("copying progress phase was not emitted")?;
    let finalizing_started =
        finalizing_started.ok_or("finalizing progress phase was not emitted")?;
    let prepare_elapsed = copying_started.duration_since(started);
    let copy_elapsed = finalizing_started.duration_since(copying_started);
    let finalizing_elapsed = completed.duration_since(finalizing_started);
    let total_elapsed = completed.duration_since(started);

    verify_output(
        destination,
        candidate.size,
        result.bytes_written,
        last_bytes_written,
        &result.sha256,
    )?;
    let record = serde_json::json!({
        "sample": context.env_name,
        "fileId": global_id,
        "path": candidate.path,
        "partitionIndex": candidate.partition_index,
        "bitlocker": candidate.bitlocker,
        "bytes": candidate.size,
        "prepareMs": duration_millis(prepare_elapsed),
        "copyMs": duration_millis(copy_elapsed),
        "finalizingMs": duration_millis(finalizing_elapsed),
        "totalMs": duration_millis(total_elapsed),
        "copyMiBPerSecond": mib_per_second(candidate.size, copy_elapsed),
        "totalMiBPerSecond": mib_per_second(candidate.size, total_elapsed),
        "progressEvents": progress_events,
        "rssBeforeMiB": rss_before_mb,
        "rssAfterMiB": rss_after_mb,
        "peakRssBeforeMiB": peak_rss_before_mb,
        "peakRssAfterMiB": peak_rss_after_mb,
        "sha256": result.sha256,
    });
    println!("FILE_EXTRACTION_BENCHMARK_JSON={record}");
    Ok(())
}

fn verify_output(
    destination: &Path,
    expected: u64,
    result_bytes: u64,
    progress_bytes: u64,
    expected_sha256: &str,
) -> Result<(), String> {
    if result_bytes != expected || progress_bytes != expected {
        return Err(format!(
            "byte count mismatch: catalog={expected} result={result_bytes} progress={progress_bytes}"
        ));
    }
    let destination_size = std::fs::metadata(destination)
        .map_err(|error| error.to_string())?
        .len();
    if destination_size != expected {
        return Err(format!(
            "destination size mismatch: catalog={expected} destination={destination_size}"
        ));
    }
    let mut file = std::fs::File::open(destination).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let destination_sha256 = hex::encode(hasher.finalize());
    if destination_sha256 != expected_sha256 {
        return Err(format!(
            "destination SHA-256 mismatch: extraction={expected_sha256} destination={destination_sha256}"
        ));
    }
    Ok(())
}

fn duration_millis(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}

fn mib_per_second(bytes: u64, duration: Duration) -> f64 {
    if duration.is_zero() {
        return 0.0;
    }
    bytes as f64 / (1024.0 * 1024.0) / duration.as_secs_f64()
}
