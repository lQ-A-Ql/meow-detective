#[path = "support/evidence_case.rs"]
mod fixture;

use domain::error::ServiceErrorCategory;
use domain::structure::SourceBinding;
use source_kernel::source_runtime::{
    invalidate_source,
    read_scope::{binding_for_scope, require_match, BindingError, SourceReadScope},
};
use transport::binding::{from_proto, to_proto};

fn case() -> fixture::EvidenceCase {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/binding-match");
    std::fs::create_dir_all(&workspace).unwrap();
    let temp = tempfile::tempdir_in(workspace).unwrap();
    let active =
        app_services::case_service::create_case(&temp.path().join("cases"), "binding-test", None)
            .unwrap();
    fixture::EvidenceCase { temp, active }
}

#[test]
fn binding_proto_round_trips_scope_identity() {
    let case = case();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let binding = case
        .active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let source = case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            let reference =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, "source-a")
                .unwrap()
                .0;
            let scope = SourceReadScope::acquire(&case.active.case_root, &reference).unwrap();
            let _ = source;
            let binding = binding_for_scope(&scope);
            assert_eq!(
                binding.capture().acquisition_id.as_str(),
                "evidence-fixture"
            );
            Ok(binding)
        })
        .unwrap();

    let proto = to_proto(&binding).unwrap();
    let restored = from_proto(&proto).expect("restore binding");
    assert_eq!(restored, binding);
}

#[test]
fn binding_match_accepts_identical_scope() {
    let case = case();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            let reference =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, "source-a")
                .unwrap()
                .0;
            let scope = SourceReadScope::acquire(&case.active.case_root, &reference).unwrap();
            let expected = binding_for_scope(&scope);
            require_match(&scope, Some(&expected)).unwrap();
            Ok(())
        })
        .unwrap();
}

#[test]
fn binding_match_rejects_foreign_fingerprint() {
    let case = case();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let error = case
        .active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            let reference =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, "source-a")
                .unwrap()
                .0;
            let scope = SourceReadScope::acquire(&case.active.case_root, &reference).unwrap();
            let current = binding_for_scope(&scope);
            let foreign = SourceBinding::new(
                current.capture().clone(),
                "00".repeat(32),
                current.generation_identity(),
                current.dependencies().to_vec(),
            )
            .unwrap();
            Ok(require_match(&scope, Some(&foreign)).unwrap_err())
        })
        .unwrap();

    assert!(error.to_string().contains("does not match"));
}

#[test]
fn binding_match_rejects_changed_acquisition() {
    let case = case();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            let reference =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, "source-a")
                .unwrap()
                .0;
            let scope = SourceReadScope::acquire(&case.active.case_root, &reference).unwrap();
            let current = binding_for_scope(&scope);
            let capture = domain::structure::SourceCaptureRef::new(
                reference,
                domain::structure::AcquisitionId("other-acquisition".into()),
            )
            .unwrap();
            let expected = SourceBinding::new(
                capture,
                current.scope_fingerprint(),
                current.generation_identity(),
                current.dependencies().to_vec(),
            )
            .unwrap();
            assert!(matches!(
                require_match(&scope, Some(&expected)),
                Err(BindingError::Changed)
            ));
            Ok(())
        })
        .unwrap();
}

#[test]
fn binding_match_rejects_revoked_scope_with_or_without_expectation() {
    let case = case();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            let reference =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, "source-a")
                .unwrap()
                .0;
            let scope = SourceReadScope::acquire(&case.active.case_root, &reference).unwrap();
            let expected = binding_for_scope(&scope);
            invalidate_source(&case.active.meta.id.0, "source-a");
            for expectation in [Some(&expected), None] {
                let error = require_match(&scope, expectation).unwrap_err();
                assert!(
                    matches!(&error, BindingError::Scope(source) if source.get_ref()
                        .is_some_and(|value| value.is::<source_kernel::source_runtime::SourceInvalidated>()))
                );
                assert_eq!(error.category(), domain::error::ErrorCategory::Validation);
                assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
            }
            Ok(())
        })
        .unwrap();
}
