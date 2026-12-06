#[path = "support/evidence_case.rs"]
mod fixture;

use domain::structure::SourceBinding;
use source_kernel::source_runtime::read_scope::{
    binding_for_scope, require_match, SourceReadScope,
};
use transport::binding::{from_proto, to_proto};

#[test]
fn binding_proto_round_trips_scope_identity() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let binding = case
        .active
        .with_conn(|conn| {
            let source = case.source(conn, "source-a", &evidence, domain::DataSourceKind::Raw);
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
            assert_eq!(binding.capture.acquisition_id.as_str(), "evidence-fixture");
            Ok(binding)
        })
        .unwrap();

    let proto = to_proto(&binding);
    let restored = from_proto(&proto).expect("restore binding");
    assert_eq!(restored, binding);
}

#[test]
fn binding_match_accepts_identical_scope() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    case.active
        .with_conn(|conn| {
            case.source(conn, "source-a", &evidence, domain::DataSourceKind::Raw);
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
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let error = case
        .active
        .with_conn(|conn| {
            case.source(conn, "source-a", &evidence, domain::DataSourceKind::Raw);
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
                current.capture.clone(),
                "00".repeat(32),
                current.generation_identity.clone(),
                current.dependencies.clone(),
            )
            .unwrap();
            Ok(require_match(&scope, Some(&foreign)).unwrap_err())
        })
        .unwrap();

    assert!(error.to_string().contains("does not match"));
}
