#[path = "support/structure_run_source_fixture.rs"]
mod fixture;

use domain::{
    structure::{AcquisitionId, RunOwner, RunState, SourceCaptureRef},
    CaseId, DataSourceKind,
};
use persistence_sqlite::{
    repositories::{
        datasource_repo::DataSourceRepo,
        source_revision_repo::SourceRevisionRepo,
        structure_run_repo::{RunRepoError, StructureRunRepo},
    },
    test_fixtures::{insert_case, structure::run::source_revision_count},
};

use fixture::{capture, derived_source, raw_source, register, source_activity, Fixture};

#[test]
fn source_query_uses_every_registered_input_and_enforces_case_scope() {
    let fixture = Fixture::new();
    let first = capture(&fixture);
    let second = raw_source(&fixture, &first.source.case_id, "second-source");
    let collection = register(&fixture, "collection", &[first.clone(), second.clone()]);
    let runs = StructureRunRepo::new(&fixture.connection);
    for source in [&first, &second] {
        assert_eq!(
            runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
                .unwrap(),
            Some(collection.clone())
        );
    }
    insert_case(&fixture.connection, "other-case", "Other").unwrap();
    let other = raw_source(&fixture, "other-case", "other-source");
    let other_run = register(&fixture, "foreign-run", std::slice::from_ref(&other));
    assert_eq!(
        runs.find_latest_for_source("other-case", &other.source.source_id)
            .unwrap(),
        Some(other_run)
    );
    for (case_id, source_id) in [
        ("other-case", first.source.source_id.as_str()),
        (
            first.source.case_id.as_str(),
            other.source.source_id.as_str(),
        ),
        (first.source.case_id.as_str(), "missing-source"),
    ] {
        assert!(runs
            .find_latest_for_source(case_id, source_id)
            .unwrap()
            .is_none());
    }
}

#[test]
fn source_query_filters_registered_captures_by_current_revision_and_acquisition() {
    let fixture = Fixture::new();
    let previous = capture(&fixture);
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions
        .current(&previous.source.case_id, &previous.source.source_id)
        .unwrap();
    content.acquisition_id = AcquisitionId::new("replacement-acquisition").unwrap();
    let current = SourceCaptureRef::new(
        revisions
            .bind(
                &previous.source.case_id,
                &previous.source.source_id,
                &content,
                true,
            )
            .unwrap(),
        content.acquisition_id,
    )
    .unwrap();
    let runs = StructureRunRepo::new(&fixture.connection);
    assert!(runs
        .find_latest_for_source(&current.source.case_id, &current.source.source_id)
        .unwrap()
        .is_none());
    let current_run = register(&fixture, "current-run", std::slice::from_ref(&current));
    register(&fixture, "newer-stale-run", std::slice::from_ref(&previous));
    let mut wrong_acquisition = current.clone();
    wrong_acquisition.acquisition_id = previous.acquisition_id;
    register(&fixture, "wrong-acquisition", &[wrong_acquisition]);
    assert_eq!(
        runs.find_latest_for_source(&current.source.case_id, &current.source.source_id)
            .unwrap(),
        Some(current_run)
    );
    let sources = DataSourceRepo::new(&fixture.connection);
    let case_id = CaseId(current.source.case_id.clone());
    let mut replacement = sources
        .find_by_case(&case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id.0 == current.source.source_id)
        .unwrap();
    sources
        .delete_cascade_with_audit(&replacement.id, "{}")
        .unwrap();
    replacement.kind = DataSourceKind::NestedRange;
    sources
        .insert_with_storage(
            &case_id,
            &replacement,
            &persistence_source::control::source_storage(&replacement.id.0, None, None),
        )
        .unwrap();
    let revision_count =
        source_revision_count(&fixture.connection, &current.source.source_id).unwrap();
    assert_eq!(revision_count, 0);
    assert!(runs.get(fixture.run.key()).unwrap().is_some());
    assert!(runs
        .find_latest_for_source(&current.source.case_id, &current.source.source_id)
        .unwrap()
        .is_none());
}

#[test]
fn source_query_prioritizes_active_runs_then_latest_native_attempt_order() {
    let fixture = Fixture::new();
    let source = capture(&fixture);
    let runs = StructureRunRepo::new(&fixture.connection);
    let newer = register(&fixture, "aaa-newer-run", std::slice::from_ref(&source));
    runs.transition(
        &newer.registration.owner,
        RunState::Queued,
        RunState::Cancelled,
    )
    .unwrap();
    assert_eq!(
        runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .unwrap()
            .key(),
        fixture.run.key()
    );
    fixture.cancel_attempt();
    assert_eq!(
        runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .unwrap()
            .key(),
        newer.key()
    );
    let next = fixture.next("retry");
    runs.retry(&fixture.run.registration.owner, RunState::Cancelled, &next)
        .unwrap();
    let latest = register(&fixture, "000-latest-run", std::slice::from_ref(&source));
    assert_eq!(
        runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .unwrap()
            .key(),
        latest.key()
    );
    runs.transition(
        &latest.registration.owner,
        RunState::Queued,
        RunState::Cancelled,
    )
    .unwrap();
    let retried = runs
        .find_latest_for_source(&source.source.case_id, &source.source.source_id)
        .unwrap()
        .unwrap();
    assert_eq!(retried.registration.owner, next);
    assert_eq!(retried.attempt_number, 2);
    runs.transition(&next, RunState::Queued, RunState::Cancelled)
        .unwrap();
    assert_eq!(
        runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .unwrap()
            .key(),
        latest.key()
    );
    let third = fixture.next("newest");
    runs.retry(&next, RunState::Cancelled, &third).unwrap();
    runs.transition(&third, RunState::Queued, RunState::Interrupted)
        .unwrap();
    assert_eq!(
        runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .unwrap()
            .registration
            .owner,
        third
    );
}

#[test]
fn source_query_matches_md_and_lv_subjects_only_in_the_current_attempt() {
    let fixture = Fixture::new();
    let parent = capture(&fixture);
    let other_parent = raw_source(&fixture, &parent.source.case_id, "second-member");
    let parents = [parent.clone(), other_parent.clone()];
    let md = derived_source(&fixture, "array-source", DataSourceKind::MdRaid, &parents);
    let lv = derived_source(
        &fixture,
        "volume-source",
        DataSourceKind::LvmLogicalVolume,
        &[md.clone(), other_parent],
    );
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(
        &fixture.run.registration.owner,
        RunState::Queued,
        RunState::Running,
    )
    .unwrap();
    for source in [&md, &lv] {
        assert!(runs
            .find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .is_none());
        source_activity(&fixture, &fixture.run.registration.owner, source);
        assert_eq!(
            runs.find_latest_for_source(&source.source.case_id, &source.source.source_id)
                .unwrap()
                .unwrap()
                .key(),
            fixture.run.key()
        );
    }
    runs.transition(
        &fixture.run.registration.owner,
        RunState::Running,
        RunState::Interrupted,
    )
    .unwrap();
    let next: RunOwner = fixture.next("derived");
    runs.retry(
        &fixture.run.registration.owner,
        RunState::Interrupted,
        &next,
    )
    .unwrap();
    for source in [&md, &lv] {
        assert!(runs
            .find_latest_for_source(&source.source.case_id, &source.source.source_id)
            .unwrap()
            .is_none());
    }
    runs.transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    source_activity(&fixture, &next, &lv);
    assert_eq!(
        runs.find_latest_for_source(&lv.source.case_id, &lv.source.source_id)
            .unwrap()
            .unwrap()
            .registration
            .owner,
        next
    );
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions
        .current(&lv.source.case_id, &lv.source.source_id)
        .unwrap();
    content.acquisition_id = AcquisitionId::new("replacement-volume-acquisition").unwrap();
    revisions
        .bind(&lv.source.case_id, &lv.source.source_id, &content, true)
        .unwrap();
    assert!(runs
        .find_latest_for_source(&lv.source.case_id, &lv.source.source_id)
        .unwrap()
        .is_none());
}

#[test]
fn source_query_uses_persisted_associations_after_evidence_removal() {
    let mut fixture = Fixture::new();
    let source = capture(&fixture);
    std::fs::remove_file(fixture.directory.path().join("source.raw")).unwrap();
    fixture
        .connection
        .with_deferred_tx(|transaction| -> Result<(), RunRepoError> {
            assert_eq!(
                StructureRunRepo::new(transaction)
                    .find_latest_for_source(&source.source.case_id, &source.source.source_id)?,
                Some(fixture.run.clone())
            );
            Ok(())
        })
        .unwrap();
    let runs = StructureRunRepo::new(&fixture.connection);
    assert!(runs.find_latest_for_source("", "source").is_err());
    assert!(runs
        .find_latest_for_source(&source.source.case_id, "")
        .is_err());
}
