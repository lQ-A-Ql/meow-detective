use app_services::cases::ApplicationLogRequest;
use app_services::cases::ApplicationLogService;
use infrastructure::logging::{LogConfig, LogDirection, LogFilter, LogLevel, LogRuntime};
use tracing_subscriber::prelude::*;

fn request(direction: LogDirection, cursors: Vec<String>) -> ApplicationLogRequest {
    ApplicationLogRequest {
        direction,
        cursors,
        filter: LogFilter::default(),
        limit_per_level: 2,
    }
}

#[test]
fn real_service_pages_share_records_and_reject_foreign_cursor_contexts() {
    let directory = tempfile::tempdir().unwrap();
    let (runtime, _guard) = LogRuntime::start(LogConfig::new(directory.path().to_owned())).unwrap();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(runtime.layer()), || {
        for item in 0..5 {
            tracing::info!(item, "service log");
        }
        tracing::warn!("warning");
        tracing::error!("error");
    });
    let service = ApplicationLogService::new(runtime.clone());
    let first = service.read(request(LogDirection::Latest, vec![])).unwrap();
    assert_eq!(
        first.pages[0]
            .data
            .records
            .iter()
            .map(|record| record.sequence)
            .collect::<Vec<_>>(),
        [4, 5]
    );
    assert_eq!(first.pages[1].data.level, LogLevel::Warning);
    let original = runtime.record(4).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &original,
        &first.pages[0].data.records[0]
    ));
    let backward = first
        .pages
        .iter()
        .map(|page| page.backward_cursor.clone())
        .collect();
    let previous = service
        .read(request(LogDirection::Backward, backward))
        .unwrap();
    assert_eq!(
        previous.pages[0]
            .data
            .records
            .iter()
            .map(|record| record.sequence)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    tracing::subscriber::with_default(tracing_subscriber::registry().with(runtime.layer()), || {
        tracing::info!("new record");
    });
    let forward: Vec<_> = first
        .pages
        .iter()
        .map(|page| page.forward_cursor.clone())
        .collect();
    let next = service
        .read(request(LogDirection::Forward, forward.clone()))
        .unwrap();
    assert_eq!(next.pages[0].data.records.len(), 1);
    assert_eq!(next.pages[0].data.records[0].message, "new record");
    let mut changed = request(LogDirection::Forward, forward);
    changed.filter.job_id = "foreign-job".into();
    assert!(service.read(changed).is_err());
    assert!(service.record("foreign-session", 1).is_err());
    assert_eq!(
        service.record(runtime.session_id(), 1).unwrap().message,
        "service log"
    );
}

#[test]
fn escaped_filters_keep_response_and_cursor_sizes_bounded() {
    let directory = tempfile::tempdir().unwrap();
    let (runtime, _guard) = LogRuntime::start(LogConfig::new(directory.path().to_owned())).unwrap();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(runtime.layer()), || {
        for item in 0..100 {
            tracing::info!(item, context = %"\n".repeat(500), "{}", "message ".repeat(300));
            tracing::warn!(item, context = %"\n".repeat(500), "{}", "message ".repeat(300));
            tracing::error!(item, context = %"\n".repeat(500), "{}", "message ".repeat(300));
        }
    });
    let service = ApplicationLogService::new(runtime);
    let mut unfiltered = request(LogDirection::Latest, vec![]);
    unfiltered.limit_per_level = 100;
    let populated = service.read(unfiltered).unwrap();
    assert!(populated
        .pages
        .iter()
        .all(|page| !page.data.records.is_empty()));
    let record_bytes = populated
        .pages
        .iter()
        .flat_map(|page| &page.data.records)
        .map(|record| serde_json::to_vec(record.as_ref()).unwrap().len())
        .sum::<usize>();
    assert!(record_bytes < 128 * 1024);
    let filter = LogFilter {
        text: "\n".repeat(256),
        target: "\n".repeat(256),
        case_id: "\n".repeat(256),
        data_source_id: "\n".repeat(256),
        job_id: "\n".repeat(256),
    };
    let mut initial = request(LogDirection::Latest, vec![]);
    initial.filter = filter.clone();
    let snapshot = service.read(initial).unwrap();
    assert!(snapshot
        .pages
        .iter()
        .all(|page| page.data.records.is_empty()));
    assert!(snapshot
        .pages
        .iter()
        .all(|page| { page.forward_cursor.len() < 512 && page.backward_cursor.len() < 512 }));
    let mut forward = request(
        LogDirection::Forward,
        snapshot
            .pages
            .into_iter()
            .map(|page| page.forward_cursor)
            .collect(),
    );
    forward.filter = filter;
    assert!(service.read(forward).is_ok());
}
