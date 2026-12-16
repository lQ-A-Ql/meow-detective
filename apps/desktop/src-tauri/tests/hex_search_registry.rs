//! Admission, lifecycle, and eviction contract for the hex search registry.

use domain::hex_search::{HexSearchMode, HexSearchPhase};
use forensics_desktop_lib::state::HexSearchAdmission;
use forensics_desktop_lib::state::HexSearchJobRegistry;
use forensics_desktop_lib::state::MAX_ACTIVE_HEX_SEARCHES;
use forensics_desktop_lib::state::MAX_HEX_SEARCH_JOBS;

#[path = "hex_search_registry/registration.rs"]
mod registration;

fn reference(case: &str, file: &str, revision: u64) -> domain::evidence_lineage::EvidenceRef {
    let (source, local) = file.strip_prefix("ds:").unwrap().split_once(':').unwrap();
    domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: case.into(),
                source_id: source.into(),
                revision,
            },
            format!("catalog-{revision}"),
        )
        .unwrap(),
        domain::FileEntryId(local.into()),
    )
    .unwrap()
}

fn start(registry: &HexSearchJobRegistry, case: &str, file: &str) -> String {
    match registry.admit(
        case,
        file,
        HexSearchMode::Hex,
        &[0x41],
        reference(case, file, 1),
        1000,
    ) {
        HexSearchAdmission::Start(status) => status.task_id,
        other => panic!("expected start for {file}, got {other:?}"),
    }
}

fn complete(registry: &HexSearchJobRegistry, case: &str, file: &str) {
    let current = registry.get(case, file).expect("entry must exist");
    assert!(
        registry.update_if_current(case, file, &current.task_id, |status| {
            status.phase = HexSearchPhase::Completed;
        })
    );
}

#[test]
fn identical_active_query_is_reused() {
    let registry = HexSearchJobRegistry::default();
    let started = start(&registry, "case", "ds:a:1");
    let HexSearchAdmission::Reuse(reused) = registry.admit(
        "case",
        "ds:a:1",
        HexSearchMode::Hex,
        &[0x41],
        reference("case", "ds:a:1", 1),
        1000,
    ) else {
        panic!("identical query must reuse");
    };
    assert_eq!(reused.task_id, started);
    assert_eq!(reused.phase, HexSearchPhase::Queued);
}

#[test]
fn different_query_replaces_the_active_search() {
    let registry = HexSearchJobRegistry::default();
    let previous = start(&registry, "case", "ds:a:1");
    let HexSearchAdmission::Replace {
        cancelled_task_id,
        status,
    } = registry.admit(
        "case",
        "ds:a:1",
        HexSearchMode::Ascii,
        b"AB",
        reference("case", "ds:a:1", 1),
        1000,
    )
    else {
        panic!("different query must replace");
    };
    assert_eq!(cancelled_task_id, previous);
    assert_ne!(status.task_id, previous);
    assert_eq!(status.phase, HexSearchPhase::Queued);
    assert!(
        !registry.update_if_current("case", "ds:a:1", &previous, |status| {
            status.scanned_bytes = 99;
        })
    );
    assert_eq!(
        registry.get("case", "ds:a:1").unwrap().task_id,
        status.task_id
    );
}

#[test]
fn admission_is_busy_at_the_active_limit() {
    let registry = HexSearchJobRegistry::default();
    for index in 0..MAX_ACTIVE_HEX_SEARCHES {
        start(&registry, "case", &format!("ds:a:{index}"));
    }
    assert_eq!(
        registry.admit(
            "case",
            "ds:a:busy",
            HexSearchMode::Hex,
            &[0x41],
            reference("case", "ds:a:busy", 1),
            1000
        ),
        HexSearchAdmission::Busy
    );
    complete(&registry, "case", "ds:a:0");
    assert!(matches!(
        registry.admit(
            "case",
            "ds:a:busy",
            HexSearchMode::Hex,
            &[0x41],
            reference("case", "ds:a:busy", 1),
            1000
        ),
        HexSearchAdmission::Start(_)
    ));
}

#[test]
fn restarting_a_terminal_entry_respects_the_active_limit_without_mutating_history() {
    let registry = HexSearchJobRegistry::default();
    let old = start(&registry, "case", "ds:old:entry");
    complete(&registry, "case", "ds:old:entry");
    for index in 0..MAX_ACTIVE_HEX_SEARCHES {
        start(&registry, "case", &format!("ds:active:{index}"));
    }
    assert_eq!(
        registry.admit(
            "case",
            "ds:old:entry",
            HexSearchMode::Hex,
            &[0x42],
            reference("case", "ds:old:entry", 1),
            1000
        ),
        HexSearchAdmission::Busy
    );
    let unchanged = registry.get("case", "ds:old:entry").unwrap();
    assert_eq!(unchanged.task_id, old);
    assert_eq!(unchanged.phase, HexSearchPhase::Completed);
    complete(&registry, "case", "ds:active:0");
    let HexSearchAdmission::Start(restarted) = registry.admit(
        "case",
        "ds:old:entry",
        HexSearchMode::Hex,
        &[0x42],
        reference("case", "ds:old:entry", 1),
        1000,
    ) else {
        panic!("released capacity must admit the restarted search");
    };
    assert_ne!(restarted.task_id, old);
    assert!(
        !registry.update_if_current("case", "ds:old:entry", &old, |status| status.phase =
            HexSearchPhase::Completed)
    );
}

#[test]
fn stale_task_updates_are_ignored() {
    let registry = HexSearchJobRegistry::default();
    let current = start(&registry, "case", "ds:a:1");
    assert!(
        !registry.update_if_current("case", "ds:a:1", "hex-search:other", |status| {
            status.scanned_bytes = 1;
        })
    );
    assert!(!registry.request_cancel("case", "ds:a:1", "hex-search:other"));
    assert_eq!(
        registry.get("case", "ds:a:1").unwrap().phase,
        HexSearchPhase::Queued
    );
    assert!(registry.request_cancel("case", "ds:a:1", &current));
    assert_eq!(
        registry.get("case", "ds:a:1").unwrap().phase,
        HexSearchPhase::Cancelling
    );
}

#[test]
fn oldest_terminal_entry_is_evicted_for_new_admissions() {
    let registry = HexSearchJobRegistry::default();
    for index in 0..MAX_HEX_SEARCH_JOBS {
        let file = format!("ds:a:{index}");
        start(&registry, "case", &file);
        complete(&registry, "case", &file);
    }
    assert!(registry.get("case", "ds:a:0").is_some());
    start(&registry, "case", "ds:b:new");
    assert!(
        registry.get("case", "ds:a:0").is_none(),
        "oldest terminal entry must be evicted"
    );
    assert!(registry.get("case", "ds:a:1").is_some());
    assert!(registry.get("case", "ds:b:new").is_some());
}

#[test]
fn active_entries_survive_eviction() {
    let registry = HexSearchJobRegistry::default();
    let active = start(&registry, "case", "ds:a:active");
    for index in 0..MAX_HEX_SEARCH_JOBS - 1 {
        let file = format!("ds:a:{index}");
        start(&registry, "case", &file);
        complete(&registry, "case", &file);
    }
    start(&registry, "case", "ds:b:new");
    assert_eq!(registry.get("case", "ds:a:active").unwrap().task_id, active);
    assert!(registry.get("case", "ds:a:0").is_none());
}

#[test]
fn a_new_revision_replaces_an_identical_query_and_rejects_old_updates() {
    let registry = HexSearchJobRegistry::default();
    let previous = start(&registry, "case", "ds:a:1");
    let expected = reference("case", "ds:a:1", 2);
    let HexSearchAdmission::Replace {
        cancelled_task_id,
        status,
    } = registry.admit(
        "case",
        "ds:a:1",
        HexSearchMode::Hex,
        &[0x41],
        expected.clone(),
        1000,
    )
    else {
        panic!("new revision must replace the previous search")
    };
    assert_eq!(cancelled_task_id, previous);
    assert_eq!(status.file_ref, expected);
    assert!(registry
        .get_reference("case", &reference("case", "ds:a:1", 1))
        .is_none());
    assert!(
        !registry.update_if_current("case", "ds:a:1", &previous, |status| {
            status.matches = vec![42];
        })
    );
    assert!(registry
        .get_reference("case", &expected)
        .unwrap()
        .matches
        .is_empty());
}

#[test]
fn changing_the_result_limit_replaces_an_identical_query() {
    let registry = HexSearchJobRegistry::default();
    let previous = start(&registry, "case", "ds:a:1");
    let HexSearchAdmission::Replace {
        cancelled_task_id,
        status,
    } = registry.admit(
        "case",
        "ds:a:1",
        HexSearchMode::Hex,
        &[0x41],
        reference("case", "ds:a:1", 1),
        5000,
    )
    else {
        panic!("a different result limit must replace the previous search")
    };
    assert_eq!(cancelled_task_id, previous);
    assert_ne!(status.task_id, previous);
}
