use super::history::visit_history;
use crate::analysis_service::{candidates::EvidenceCandidate, error::AnalysisServiceError};
use artifacts_browser::{
    sqlite::DatabaseSnapshot,
    test_support::{chromium_history_bytes, HistoryUrl, HistoryVisit},
};
use domain::FileEntryId;
use std::sync::atomic::AtomicBool;

fn database() -> Vec<u8> {
    chromium_history_bytes(
        &[HistoryUrl {
            id: 1,
            url: Some("https://example.test/"),
            title: Some("Page"),
            visit_count: 1,
            raw_time: Some(13_300_000_000_000_001),
        }],
        &[HistoryVisit {
            id: 1,
            url_id: 1,
            raw_time: Some(13_300_000_000_000_001),
        }],
        &[],
    )
    .unwrap()
}

fn candidate() -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: FileEntryId("history".into()),
        data_source_id: "source-browser".into(),
        partition_index: None,
        path: "Users/A/AppData/Local/Google/Chrome/User Data/Default/History".into(),
        size: 0,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "input-one".into(),
        companions: Vec::new(),
        evidence_kind: "browser".into(),
        parser: "browser.history".into(),
        category: "BrowserHistory".into(),
        modified_at: None,
    }
}

#[test]
fn browser_database_projects_typed_history_rows() {
    let mut database = DatabaseSnapshot::from_bytes(&database()).unwrap();
    let mut artifacts = Vec::new();
    let mut timeline_events = Vec::new();
    super::chromium::visit(
        &mut database,
        &candidate(),
        "Chrome",
        "Default",
        &AtomicBool::new(false),
        &mut |mut outcome| {
            artifacts.append(&mut outcome.artifacts);
            timeline_events.append(&mut outcome.timeline_events);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(artifacts.len(), 1);
    assert_eq!(timeline_events.len(), 1);
    assert_eq!(artifacts[0].attrs["visitId"], "1");
    assert_eq!(artifacts[0].attrs["rawTimestamp"], "13300000000000001");
}

#[test]
fn browser_database_rejects_invalid_bytes_and_propagates_sink_errors() {
    assert!(DatabaseSnapshot::from_bytes(b"invalid").is_err());
    let mut database = DatabaseSnapshot::from_bytes(&database()).unwrap();
    let error = visit_history(
        &mut database,
        &candidate(),
        "Chrome",
        "Default",
        &AtomicBool::new(false),
        &mut |_| -> Result<(), AnalysisServiceError> {
            Err(AnalysisServiceError::InvalidInput(
                "callback failure".into(),
            ))
        },
    )
    .unwrap_err();
    assert!(matches!(error, AnalysisServiceError::InvalidInput(_)));
}
