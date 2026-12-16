use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::Ordering,
};

use domain::{structure::AcquisitionId, DataSourceId, FileEntryId};
use evidence_access::source_runtime::nested_range::NestedRangeFactory;
use evidence_core::EvidenceReaderFactory;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::NestedRangeLocator;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::test_fixtures::is_commit_hook_constraint;
use persistence_sqlite::test_fixtures::nested_registration_counts;
use persistence_sqlite::test_fixtures::replace_nested_parent_on_begin;
use persistence_sqlite::test_fixtures::touch_nested_parent_on_commit;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};

use super::{change_parent_revision, fixture, materialize, parent_revision, setup, vhd_bytes};

#[test]
fn bound_nested_reader_keeps_the_verified_parent_revision() {
    let case = setup();
    let connection = case.active.write_session().unwrap();
    let expected = SourceRevisionRepo::new(&*connection)
        .current(&case.active.meta.id.0, "parent")
        .unwrap()
        .0;
    let locator = NestedRangeLocator {
        parent_id: DataSourceId("parent".into()),
        file_id: FileEntryId("child".into()),
        revision: parent_revision(&*connection, &case),
        length: vhd_bytes().len() as u64 - 512,
    };
    let factory =
        NestedRangeFactory::from_locator(&case.active.case_root, &case.active.meta.id, &locator);
    let (mut reader, scope) = factory.open_bound_reader().unwrap();
    assert_eq!(*scope.source(), expected);
    reader.seek(SeekFrom::Start(1024)).unwrap();
    let mut actual = [0; 32];
    reader.read_exact(&mut actual).unwrap();
    assert_eq!(actual, vhd_bytes()[1024..1056]);
    let writer = CaseWriteSession::open_existing(&case.active.case_root.join("app.db")).unwrap();
    let (_, mut content) = SourceRevisionRepo::new(&writer)
        .current(&case.active.meta.id.0, "parent")
        .unwrap();
    content.acquisition_id = AcquisitionId(format!("replaced:{}", uuid::Uuid::new_v4()));
    let replaced = SourceRevisionRepo::new(&writer)
        .bind(&case.active.meta.id.0, "parent", &content, true)
        .unwrap();
    assert_ne!(replaced, expected);
    assert_eq!(*scope.source(), expected);
    assert!(scope.validate_full().is_err());
    actual.fill(0xa5);
    assert!(reader.read(&mut actual).is_err());
    assert_eq!(actual, [0; 32]);
}

#[test]
fn nested_factory_reader_validates_changed_parent_at_eof() {
    let case = setup();
    let connection = case.active.write_session().unwrap();
    let locator = NestedRangeLocator {
        parent_id: DataSourceId("parent".into()),
        file_id: FileEntryId("child".into()),
        revision: parent_revision(&*connection, &case),
        length: vhd_bytes().len() as u64 - 512,
    };
    let factory =
        NestedRangeFactory::from_locator(&case.active.case_root, &case.active.meta.id, &locator);
    let mut reader = factory.open_reader().unwrap();
    reader.seek(SeekFrom::End(0)).unwrap();
    change_parent_revision(&case);
    let mut bytes = [0xa5; 16];
    assert!(reader.read(&mut bytes).is_err());
    assert_eq!(bytes, [0; 16]);
}

#[test]
fn nested_registration_rejects_parent_replacement_after_reader_validation() {
    reject_replacement_after_validation(false);
}

#[test]
fn nested_reuse_rejects_parent_replacement_after_reader_validation() {
    reject_replacement_after_validation(true);
}

fn reject_replacement_after_validation(reuse: bool) {
    let case = setup();
    let mut connection =
        CaseWriteSession::open_existing(&case.active.case_root.join("app.db")).unwrap();
    let revision = parent_revision(&connection, &case);
    let existing = reuse.then(|| {
        materialize(&mut connection, &case, &revision)
            .unwrap()
            .result
    });
    let parent = SourceRevisionRepo::new(&connection)
        .current(&case.active.meta.id.0, "parent")
        .unwrap()
        .0;
    let published =
        replace_nested_parent_on_begin(&mut connection, &case.active.meta.id.0, "parent").unwrap();
    let result = materialize(&mut connection, &case, &revision);
    assert!(
        result.is_err(),
        "nested registration unexpectedly succeeded"
    );
    assert!(
        published.load(Ordering::Acquire),
        "parent replacement hook did not run; error={:?}",
        result.as_ref().err()
    );
    assert!(!connection.in_transaction());
    if let Some(existing) = existing {
        let inputs = SourceRevisionRepo::new(&connection)
            .inputs(&case.active.meta.id.0, &existing.derived_data_source_id)
            .unwrap();
        assert_eq!(inputs, [parent]);
    } else {
        assert_no_nested_registration(&connection, &case);
    }
}

#[test]
fn nested_registration_fence_rejects_file_change_during_commit() {
    let case = setup();
    let mut connection =
        CaseWriteSession::open_existing(&case.active.case_root.join("app.db")).unwrap();
    let revision = parent_revision(&connection, &case);
    let path = case.temp.path().join("nested-parent/child.vhd");
    let changed = touch_nested_parent_on_commit(&mut connection, &path).unwrap();
    let result = materialize(&mut connection, &case, &revision);
    assert!(
        changed.load(Ordering::Acquire),
        "parent file change hook did not run; error={:?}",
        result.as_ref().err()
    );
    assert!(
        matches!(
            &result,
            Err(app_services::nested_evidence_service::NestedEvidenceError::Database(error))
                if is_commit_hook_constraint(error)
        ),
        "expected a commit-hook constraint; error={:?}",
        result.as_ref().err()
    );
    assert!(!connection.in_transaction());
    assert_no_nested_registration(&connection, &case);
}

fn assert_no_nested_registration(
    connection: &(impl CaseReadAccess + ?Sized),
    case: &fixture::EvidenceCase,
) {
    assert_eq!(
        DataSourceRepo::new(connection)
            .find_by_case(&case.active.meta.id)
            .unwrap()
            .len(),
        1
    );
    for (table, count) in [
        "nested_range_sources",
        "nested_evidence_lineage",
        "structure_view_inputs",
    ]
    .into_iter()
    .zip(nested_registration_counts(connection).unwrap())
    {
        assert_eq!(count, 0, "{table}");
    }
}
