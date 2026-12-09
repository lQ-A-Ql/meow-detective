use crate as structure_runtime;
#[path = "../support/native_catalog_runtime_fixture.rs"]
mod catalog_fixture;
#[path = "../support/native_catalog_runtime_input.rs"]
mod catalog_input;
#[path = "../support/native_catalog_runtime_observed.rs"]
mod catalog_observed;
#[path = "../support/native_catalog_runtime_state.rs"]
mod catalog_state;
#[path = "../support/native_catalog_writer.rs"]
mod catalog_writer;
#[path = "../support/core_runtime_fixture.rs"]
mod raw_fixture;
#[path = "../support/structure_runtime_run.rs"]
mod runs;

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use domain::structure::{
    ActivityState, CancellationScope, ResourceKind, StructureSubmission, TargetFailure,
    TargetStatus,
};
use rusqlite::functions::FunctionFlags;
use structure_runtime::structure_runtime::{
    native_catalog::{
        published_source_seed, register_native_catalog, register_published_catalog,
        NATIVE_CATALOG_SOURCE_ROLE,
    },
    registered_registry, registered_source_seed, run, source_scope_id, ExecutableRegistry,
    NativeActivityResult, RuntimeStart,
};

#[test]
fn native_catalog_worker_allows_case_writes_during_actual_filesystem_enumeration() {
    let fixture = catalog_fixture::Fixture::new();
    let input = fixture.input("native-writer");
    let request = fixture.request(vec![input.capture.clone()]);
    let mut seed = registered_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    seed.native_roles = [NATIVE_CATALOG_SOURCE_ROLE.into()].into_iter().collect();
    let writer = Arc::new(catalog_writer::CatalogWriter {
        database: fixture.root.path().join("app.db"),
        case_id: fixture.case_id.clone(),
        commits: AtomicUsize::new(0),
    });
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_catalog(
        &mut registry,
        vec![input.clone()],
        Some(writer.clone()),
        None,
    )
    .unwrap();
    let owner = fixture.running(&request, "native-writer");
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(writer.commits.load(Ordering::Acquire) > 0);
    assert!(fixture.connection.is_autocommit());
    assert_eq!(fixture.state(&input.capture), "ready");
    assert!(report.activities.iter().all(|activity| {
        activity.state == ActivityState::Succeeded && activity.output_receipt.is_some()
    }));
    let namespace = report
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Namespace(result) => Some(result),
            _ => None,
        })
        .unwrap();
    let mut pages = namespace
        .pages(fixture.root.path(), &fixture.cancel)
        .unwrap();
    let mut paths = Vec::new();
    while let Some(page) = pages.next_page().unwrap() {
        paths.extend(page.page.entries.into_iter().map(|entry| entry.path));
    }
    pages.finish().unwrap();
    assert!(paths
        .iter()
        .any(|path| path.ends_with("REPORT/DATA/VALUES.BIN")));
    let observer = persistence_sqlite::open_existing(&writer.database).unwrap();
    let case = persistence_sqlite::repositories::case_repo::CaseRepo::new(&observer)
        .find_by_id(&fixture.case_id)
        .unwrap()
        .unwrap();
    assert_eq!(case.name, "Updated during native filesystem enumeration");
}

#[test]
fn catalog_binding_limit_preserves_exact_bytes_without_registering_an_activity() {
    let fixture = catalog_fixture::Fixture::new();
    let input = fixture.observed_directory("catalog-output-limit");
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.resource_policy.page_bytes = 64;
    let mut seed = structure_runtime::structure_runtime::native_discovery::native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    seed.native_roles = [NATIVE_CATALOG_SOURCE_ROLE.into()].into_iter().collect();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_catalog(&mut registry, vec![input.clone()], None, None).unwrap();
    let required = binding_bytes(&registry, &request, &seed);
    let owner = fixture.running(&request, "catalog-output-limit");
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activity_count, 0);
    assert!(report.activities.is_empty());
    assert!(required > 64);
    assert_eq!(
        report.goal_results[0].error,
        Some(domain::structure::StructureGoalFailure::Target {
            failure: TargetFailure::ResourceLimit {
                resource: ResourceKind::Bytes,
                required,
                limit: 64,
            }
        })
    );
    assert!(
        persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
            &fixture.connection,
        )
        .list_activities(&owner.key, &owner.attempt_id, Default::default())
        .unwrap()
        .entries
        .is_empty()
    );
    assert!(!fixture.cancel.load(Ordering::Acquire));
    assert!(report.native_results.is_empty());
    assert!(report
        .target_results
        .iter()
        .all(|result| result.status != TargetStatus::Verified));
}

#[test]
fn native_probe_binding_limit_preserves_a_target_resource_failure_without_registration() {
    use structure_runtime::structure_runtime::native_discovery::{
        native_source_seed, register_native_discovery,
    };

    let fixture = catalog_fixture::Fixture::new();
    let input = fixture.input("probe-output-limit");
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.resource_policy.page_bytes = 64;
    let seed = native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let required = binding_bytes(&registry, &request, &seed);
    let owner = fixture.running(&request, "probe-output-limit");
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activity_count, 0);
    assert!(report.activities.is_empty());
    assert!(required > 64);
    assert_eq!(
        report.goal_results[0].error,
        Some(domain::structure::StructureGoalFailure::Target {
            failure: TargetFailure::ResourceLimit {
                resource: ResourceKind::Bytes,
                required,
                limit: 64,
            }
        })
    );
    assert!(report.native_results.is_empty());
    assert!(!fixture.cancel.load(Ordering::Acquire));
}

fn binding_bytes(
    registry: &ExecutableRegistry,
    request: &domain::structure::StructureRequest,
    seed: &structure_runtime::structure_runtime::frontier::CapabilityEntry,
) -> u64 {
    use structure_runtime::structure_runtime::{
        frontier::{CapabilityIndex, Frontier},
        BindingContext, BindingDecision,
    };

    let mut capabilities = CapabilityIndex::with_limits(8, 64).unwrap();
    capabilities
        .prepare_batch(std::slice::from_ref(seed), &mut Frontier::new(8).unwrap())
        .unwrap()
        .publish();
    let captures = request
        .source_scope
        .iter()
        .map(|capture| {
            (
                domain::structure::canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect();
    let operations = registry.matching(seed);
    assert_eq!(operations.len(), 1);
    let BindingDecision::Bound(definitions) = operations[0]
        .bind(&BindingContext {
            request,
            changed: seed,
            capabilities: &capabilities,
            admitted_captures: &captures,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("the actual source must bind its producer");
    };
    assert_eq!(definitions.len(), 1);
    serde_json::to_vec(&definitions[0]).unwrap().len() as u64
}

#[test]
fn namespace_policy_bounds_actual_pages_and_reaches_eof_with_every_file() {
    let fixture = catalog_fixture::Fixture::new();
    let input = fixture.observed_directory_with_files(
        "bounded-pages",
        &[
            ("evidence-alpha.txt", b"first"),
            ("evidence-beta-with-a-longer-name.txt", b"second"),
            ("evidence-gamma.txt", b"third"),
            ("evidence-delta-with-another-long-name.txt", b"fourth"),
            ("evidence-epsilon.txt", b"fifth"),
        ],
    );
    let mut expected = None;
    for rows in [1, 2] {
        let mut request = fixture.request(vec![input.capture.clone()]);
        request.resource_policy.page_rows = rows;
        request.resource_policy.page_bytes = 32 * 1024;
        let owner = fixture.running(&request, &format!("bounded-pages-{rows}"));
        let mut registry = ExecutableRegistry::new(8).unwrap();
        register_published_catalog(&mut registry).unwrap();
        let seed = published_source_seed(
            &fixture.connection,
            &input.capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap();
        let report = run(
            RuntimeStart {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                registry: &registry,
                owner: &owner,
                submission: &StructureSubmission::from_registered(&request).unwrap(),
                cancel: &fixture.cancel,
            },
            vec![seed],
            vec![],
        )
        .unwrap();
        let namespace = report
            .native_results
            .values()
            .find_map(|result| match result {
                NativeActivityResult::Namespace(result) => Some(result),
                _ => None,
            })
            .unwrap();
        assert!(namespace.checkpoint.eof);
        assert_eq!(namespace.checkpoint.verified_objects, 6);
        let mut pages = namespace
            .pages(fixture.root.path(), &fixture.cancel)
            .unwrap();
        let mut paths = std::collections::BTreeSet::new();
        let mut files = std::collections::BTreeSet::new();
        let mut page_count = 0;
        while let Some(page) = pages.next_page().unwrap() {
            assert!(page.page.entries.len() <= rows as usize);
            assert!(serde_json::to_vec(&page.page).unwrap().len() <= 32 * 1024);
            for entry in page.page.entries {
                if entry.entry_type == domain::EntryType::File {
                    files.insert(entry.name);
                }
                assert!(paths.insert(entry.path));
            }
            page_count += 1;
        }
        pages.finish().unwrap();
        assert_eq!(page_count, 6u64.div_ceil(u64::from(rows)));
        assert_eq!(paths.len(), 6);
        assert_eq!(
            files,
            [
                "evidence-alpha.txt",
                "evidence-beta-with-a-longer-name.txt",
                "evidence-gamma.txt",
                "evidence-delta-with-another-long-name.txt",
                "evidence-epsilon.txt",
            ]
            .map(String::from)
            .into_iter()
            .collect()
        );
        if let Some(expected) = &expected {
            assert_eq!(&paths, expected);
        } else {
            expected = Some(paths);
        }
    }
}

#[test]
fn a_deadline_expiring_during_terminal_cas_prevents_receipt_and_success_publication() {
    publication_control(false);
}

#[test]
fn run_cancellation_during_terminal_cas_prevents_receipt_and_success_publication() {
    publication_control(true);
}

fn publication_control(cancel_run: bool) {
    let fixture = raw_fixture::Fixture::new();
    let capture = fixture.source("publication-control", &[0x53; 4096]);
    let mut request = fixture.request(vec![capture.clone()]);
    let cancel = Arc::new(AtomicBool::new(false));
    let token = cancel.clone();
    let deadline = chrono::Utc::now().timestamp_millis() as u64 + 10_000;
    if !cancel_run {
        request.resource_policy.deadline_unix_ms = Some(deadline);
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    fixture
        .connection
        .create_scalar_function(
            "control_at_terminal_cas",
            0,
            FunctionFlags::SQLITE_UTF8,
            move |_| {
                observed.fetch_add(1, Ordering::AcqRel);
                if cancel_run {
                    token.store(true, Ordering::Release);
                } else {
                    let remaining =
                        deadline.saturating_sub(chrono::Utc::now().timestamp_millis() as u64);
                    std::thread::sleep(std::time::Duration::from_millis(remaining + 2));
                }
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER control_at_success
             AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
             BEGIN SELECT control_at_terminal_cas(); END;",
        )
        .unwrap();
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "publication-control",
        "attempt",
        "owner",
    );
    let registry = registered_registry().unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::Acquire), 1);
    assert_eq!(cancel.load(Ordering::Acquire), cancel_run);
    let failure = if cancel_run {
        TargetFailure::Cancelled {
            scope: CancellationScope::Run,
        }
    } else {
        TargetFailure::DeadlineExceeded
    };
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].failure, Some(failure));
    assert!(report.activities[0].output_receipt.is_none());
    assert_eq!(report.target_results.len(), 1);
    assert_ne!(report.target_results[0].status, TargetStatus::Verified);
    let observer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    for table in [
        "structure_receipt_bodies",
        "structure_run_activity_checkpoints",
    ] {
        let count: i64 = observer
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
    let events =
        persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(&observer)
            .list_events(
                &owner.key,
                persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
            )
            .unwrap();
    assert!(events.next_cursor.is_none());
    assert!(events.entries.iter().all(|record| !matches!(
        record.event,
        persistence_sqlite::repositories::structure_run_repo::RunEvent::ActivityStateChanged {
            state: ActivityState::Succeeded,
            ..
        }
    )));
    assert!(fixture.connection.is_autocommit());
}
