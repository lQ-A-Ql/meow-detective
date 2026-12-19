use super::*;
use crate::case_service;
use domain::report::{
    ReportFormat as ReportFormatDto, ReportScope as ReportScopeDto,
    ReportStatus as ReportStatusDto, SaveReportRequest,
};
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::test_fixtures as fixtures;
use persistence_sqlite::CaseReadAccess;
use std::sync::Arc;

mod confirmed;
mod lineage;
mod lineage_large;
mod lineage_owner;
mod process;
mod recovery;
use crate::tests::unified_import_fixture;

fn imported_case() -> (tempfile::TempDir, source_kernel::source_db::ActiveCase) {
    imported_case_with_sources(1)
}

fn imported_case_with_sources(
    count: usize,
) -> (tempfile::TempDir, source_kernel::source_db::ActiveCase) {
    imported_case_with_evidence(count, |source_path, _| {
        let evidence = source_path.join("Windows/System32/config");
        std::fs::create_dir_all(&evidence).unwrap();
        std::fs::write(
            evidence.join("SOFTWARE"),
            testing::builders::synthetic_software_hive(),
        )
        .unwrap();
    })
}

fn imported_case_with_evidence(
    count: usize,
    prepare: impl Fn(&std::path::Path, usize),
) -> (tempfile::TempDir, source_kernel::source_db::ActiveCase) {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/report-fixtures");
    std::fs::create_dir_all(&directory).unwrap();
    let root = tempfile::tempdir_in(directory).unwrap();
    let active =
        case_service::create_case(&root.path().join("cases"), "report-acceptance", None).unwrap();
    for index in 0..count {
        let source_path = root.path().join(format!("evidence-{index}"));
        prepare(&source_path, index);
        let mut connection = active.write_session().unwrap();
        let existing = DataSourceRepo::new(&*connection)
            .find_by_case(&active.meta.id)
            .unwrap();
        let job = JobRepo::new(&*connection)
            .create(&active.meta.id.0, "report fixture import")
            .unwrap();
        let config = import_precheck::prepare_import_source_config_from_path(
            source_path.to_str().unwrap(),
            domain::DataSourcePlatform::Windows,
        )
        .unwrap();
        unified_import_fixture::execute(
            &mut connection,
            &active.meta.id,
            &active.case_root,
            config,
            &job,
            unified_import_fixture::ImportSettings {
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                cancel: &Arc::new(AtomicBool::new(false)),
                capabilities:
                    &crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
            },
        )
        .unwrap();
        let source = DataSourceRepo::new(&*connection)
            .find_by_case(&active.meta.id)
            .unwrap()
            .into_iter()
            .find(|source| !existing.iter().any(|known| known.id == source.id))
            .unwrap()
            .id;
        let row = persistence_sqlite::repositories::SourceCapabilityRepo::new(&*connection)
            .get(&active.meta.id.0, &source.0, "artifacts")
            .unwrap()
            .unwrap();
        assert!(row.result_receipt_id.is_some());
        assert!(row.result_generation_name.is_some());
    }
    (root, active)
}

fn request(case: &domain::CaseMeta, format: ReportFormatDto) -> ExportReportRequest {
    ExportReportRequest {
        case_id: case.id.0.clone(),
        format,
        scope: ReportScopeDto::default(),
        data_source_id: None,
        analysis_receipts: Vec::new(),
    }
}

#[test]
fn fresh_import_exports_four_formats_and_saves_verified_report() {
    let (root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    for format in [
        ReportFormatDto::Html,
        ReportFormatDto::Csv,
        ReportFormatDto::Json,
        ReportFormatDto::Markdown,
    ] {
        let request = request(&active.meta, format);
        let context = ReportExportContext {
            connection: &mut connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &request,
            cancel: &cancel,
        };
        let document = read_report_document_for_case(&context.read()).unwrap();
        assert!(document.sources[0].summary_available);
        assert_eq!(document.sources[0].summary.operating_system.record_count, 6);
        let exported = export_report_for_case(context).unwrap();
        assert_eq!(exported.status, ReportStatusDto::Completed);
        let versions = fixtures::document_facts(&*connection).unwrap();
        assert_eq!(
            versions.len(),
            get_report_history(&*connection, &active.meta.id.0)
                .unwrap()
                .len()
        );
        let version = versions.last().unwrap();
        assert!(version.definition().payload["examiner"].is_null());
        let audit = fixtures::generation_audit_count(&*connection, Some(&exported.id)).unwrap();
        assert_eq!(audit, 1);
        let content =
            std::fs::read(active.case_root.join("reports").join(&exported.file_name)).unwrap();
        assert_eq!(exported.file_size, Some(content.len() as u64));
        assert_eq!(
            exported.sha256.as_deref(),
            Some(infrastructure::hashing::sha256_bytes(&content).as_str())
        );
        let save = SaveReportRequest {
            case_id: active.meta.id.0.clone(),
            report_id: exported.id,
            destination: root
                .path()
                .join(format!("saved.{}", format.extension()))
                .to_string_lossy()
                .into_owned(),
            overwrite: false,
        };
        save_report_for_case(&*connection, &active.case_root, &save).unwrap();
        assert_eq!(std::fs::read(&save.destination).unwrap(), content);
        assert!(save_report_for_case(&*connection, &active.case_root, &save).is_err());
        if format == ReportFormatDto::Json {
            let json: serde_json::Value = serde_json::from_slice(&content).unwrap();
            assert!(json.get("timeline_events").is_none());
            assert!(json.get("artifacts").is_none());
        }
    }
    assert_eq!(
        get_report_history(&*connection, &active.meta.id.0)
            .unwrap()
            .len(),
        4
    );
    assert!(get_report_history(&*connection, "another-case")
        .unwrap()
        .is_empty());
}

#[test]
fn save_verifies_content_before_replacing_destination() {
    let (root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let request = request(&active.meta, ReportFormatDto::Json);
    let exported = export_report_for_case(ReportExportContext {
        connection: &mut connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &request,
        cancel: &AtomicBool::new(false),
    })
    .unwrap();
    let source = active.case_root.join("reports").join(&exported.file_name);
    let original = std::fs::read(&source).unwrap();
    let destination = root.path().join("saved.json");
    std::fs::write(&destination, b"previous report").unwrap();
    let save = SaveReportRequest {
        case_id: active.meta.id.0.clone(),
        report_id: exported.id,
        destination: destination.to_string_lossy().into_owned(),
        overwrite: true,
    };
    let mut changed = original.clone();
    changed[0] ^= 1;
    std::fs::write(&source, &changed).unwrap();
    let error = save_report_for_case(&*connection, &active.case_root, &save).unwrap_err();
    assert!(error.to_string().contains("integrity check failed"));
    assert_eq!(std::fs::read(&destination).unwrap(), b"previous report");
    std::fs::write(&source, &original[..original.len() - 1]).unwrap();
    let error = save_report_for_case(&*connection, &active.case_root, &save).unwrap_err();
    assert!(error.to_string().contains("size check failed"));
    assert_eq!(std::fs::read(&destination).unwrap(), b"previous report");
    std::fs::write(&source, &original).unwrap();
    save_report_for_case(&*connection, &active.case_root, &save).unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), original);
}

#[test]
fn output_failure_and_cancellation_are_persisted_as_terminal_states() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    std::fs::remove_dir(active.case_root.join("reports")).unwrap();
    std::fs::write(active.case_root.join("reports"), b"occupied").unwrap();
    let request = request(&active.meta, ReportFormatDto::Json);
    assert!(export_report_for_case(ReportExportContext {
        connection: &mut connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &request,
        cancel: &AtomicBool::new(false)
    })
    .is_err());
    assert!(matches!(
        export_report_for_case(ReportExportContext {
            connection: &mut connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &request,
            cancel: &AtomicBool::new(true)
        }),
        Err(ReportError::Cancelled)
    ));
    let history = get_report_history(&*connection, &active.meta.id.0).unwrap();
    assert!(history
        .iter()
        .any(|item| item.status == ReportStatusDto::Failed && item.error_code.is_some()));
    assert!(history
        .iter()
        .any(|item| item.status == ReportStatusDto::Cancelled));
    assert!(history.iter().all(|item| item.progress != Some(100)));
}

#[test]
fn failed_report_completion_keeps_facts_audit_and_file_invisible() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let before = fixtures::assertion_count(&*connection).unwrap();
    fixtures::reject_completion(&*connection).unwrap();
    let request = request(&active.meta, ReportFormatDto::Json);
    assert!(export_report_for_case(ReportExportContext {
        connection: &mut connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &request,
        cancel: &AtomicBool::new(false),
    })
    .is_err());
    let after = fixtures::assertion_count(&*connection).unwrap();
    assert_eq!(before, after);
    assert_eq!(
        std::fs::read_dir(active.case_root.join("reports"))
            .unwrap()
            .count(),
        0
    );
    let audits = fixtures::generation_audit_count(&*connection, None).unwrap();
    assert_eq!(audits, 0);
    assert_eq!(
        get_report_history(&*connection, &active.meta.id.0).unwrap()[0].status,
        ReportStatusDto::Failed
    );
}

#[test]
fn report_publication_rolls_back_when_the_job_has_already_ended() {
    let (_root, active) = imported_case();
    let mut db = active.write_session().unwrap();
    let job = JobRepo::new(&*db)
        .create(&active.meta.id.0, "Report export")
        .unwrap();
    JobRepo::new(&*db).cancel(&job, "cancelled").unwrap();
    let request = request(&active.meta, ReportFormatDto::Json);
    let result = export_report_for_job(
        ReportExportContext {
            connection: &mut db,
            case: &active.meta,
            case_root: &active.case_root,
            request: &request,
            cancel: &AtomicBool::new(false),
        },
        &job,
    );
    assert!(result.is_err());
    let history = get_report_history(&*db, &active.meta.id.0).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, ReportStatusDto::Failed);
    assert!(!active
        .case_root
        .join("reports")
        .join(&history[0].file_name)
        .exists());
    assert_eq!(
        JobRepo::new(&*db).find_by_id(&job).unwrap().unwrap().status,
        "cancelled"
    );
}
