use app_services::case_service;
use std::{fs::OpenOptions, path::PathBuf};

#[path = "support/real_sample_case_lifecycle.rs"]
mod case_lifecycle;
#[path = "support/real_sample_completion.rs"]
mod completion;
#[path = "support/real_sample_query_checks.rs"]
mod query_checks;

#[test]
#[ignore = "requires FORENSICS_LIFECYCLE_CASE_ROOT, FORENSICS_LIFECYCLE_RUN_ID and FORENSICS_PERF_OUTPUT"]
fn retained_real_case_lifecycle_acceptance() {
    let root = PathBuf::from(
        std::env::var_os("FORENSICS_LIFECYCLE_CASE_ROOT").expect("explicit retained case required"),
    )
    .canonicalize()
    .unwrap();
    let configured = PathBuf::from(
        std::env::var_os("FORENSICS_PERF_OUTPUT").expect("explicit sample output required"),
    )
    .canonicalize()
    .unwrap();
    assert!(root.starts_with(&configured));
    let active = case_service::open_case(&root).unwrap();
    let output = root.parent().unwrap().parent().unwrap();
    let (source, original, completion) = {
        let connection = active.write_session().unwrap();
        let current = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
            &*connection,
        )
        .get(&domain::structure::RunKey {
            case_id: active.meta.id.0.clone(),
            run_id: std::env::var("FORENSICS_LIFECYCLE_RUN_ID").unwrap(),
        })
        .unwrap()
        .unwrap();
        let completion = completion::require_confirmed_completion(&*connection, &root, &current);
        let source =
            case_lifecycle::select_source(&*connection, &active.case_root, &active.meta.id);
        let original = query_checks::run(&*connection, &active.case_root, &active.meta.id, &source);
        (source, original, completion)
    };
    assert_eq!(original["allRequiredPassed"], true);
    let mut result = case_lifecycle::run(active, &source, output, &original);
    result["completion"] = completion;
    let report = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output.join("lifecycle.json"))
        .unwrap();
    serde_json::to_writer_pretty(report, &result).unwrap();
}
