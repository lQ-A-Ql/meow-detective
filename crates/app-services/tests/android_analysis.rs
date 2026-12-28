#![cfg(feature = "android")]

use std::fs;

use app_services::analysis::{
    get_source_android_device_info, get_source_android_package_summary, AnalysisSourceReadRuntime,
};
use domain::{CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::store::ScanDirection;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;

#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/android_fjall_regression.rs"]
mod fjall_regression;

#[test]
fn android_analysis_persists_standard_device_and_package_manager_metadata() {
    let case_root = temporary_directory();
    let evidence_root = temporary_directory();
    write_android_artifacts(evidence_root.path());

    let case_id = CaseId("case-android-analysis".to_string());
    let mut case_connection = case_connection(&case_id, case_root.path());

    let source = register_source(
        &case_connection,
        &case_id,
        case_root.path(),
        evidence_root.path(),
    );
    let runtime = AnalysisSourceReadRuntime::default();
    let result = confirmed_analysis::artifacts(
        &mut case_connection,
        case_root.path(),
        &case_id,
        &source.id,
        &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let run: domain::analysis_query::AndroidAnalysisRunDto =
        serde_json::from_value(result.details["analysis"].clone()).unwrap();
    assert_eq!(run.device_fact_count, 7, "{:?}", run.warnings);
    assert_eq!(run.package_count, 2);
    let before = source_manifest(case_root.path(), &source.id);
    let receipt = current_receipt(&case_connection, &case_id, &source.id);

    let device = get_source_android_device_info(
        &case_connection,
        case_root.path(),
        &case_id,
        &source.id,
        &receipt,
    )
    .expect("read device facts");
    assert_eq!(device.result.as_ref(), Some(&receipt));
    assert_eq!(device.model.as_deref(), Some("Pixel Test"));
    assert_eq!(device.android_version.as_deref(), Some("15"));
    assert_eq!(device.android_id.as_deref(), Some("abcdef0123456789"));
    assert_eq!(device.imei, None);
    assert!(device
        .facts
        .iter()
        .any(|fact| fact.field == "deviceName" && fact.value == "Forensic Pixel"));

    let packages = get_source_android_package_summary(
        &case_connection,
        case_root.path(),
        &case_id,
        &source.id,
        &receipt,
        0,
        50,
        &runtime,
    )
    .expect("read package metadata");
    assert_eq!(packages.result.as_ref(), Some(&receipt));
    assert_eq!(packages.total_count, 2);
    assert_eq!(packages.packages[0].package_name, "org.example.app");
    assert_eq!(packages.packages[0].version_code.as_deref(), Some("42"));
    assert_eq!(packages.packages[0].uid, Some(10_042));
    assert!(packages.packages[0].install_time.is_some());
    assert_eq!(packages.packages[0].user_id, Some(0));
    assert_eq!(packages.packages[0].user_state.as_deref(), Some("disabled"));
    assert!(packages
        .packages
        .iter()
        .any(|package| package.package_name == "org.example.listonly"));

    for offset in [1, 2] {
        let page = get_source_android_package_summary(
            &case_connection,
            case_root.path(),
            &case_id,
            &source.id,
            &receipt,
            offset,
            1,
            &runtime,
        )
        .unwrap();
        assert_eq!(page.result.as_ref(), Some(&receipt));
        assert_eq!(page.total_count, packages.total_count);
        assert_eq!(
            page.packages
                .iter()
                .map(|package| &package.package_name)
                .collect::<Vec<_>>(),
            packages
                .packages
                .iter()
                .skip(offset as usize)
                .take(1)
                .map(|package| &package.package_name)
                .collect::<Vec<_>>()
        );
    }
    confirmed_analysis::artifacts(
        &mut case_connection,
        case_root.path(),
        &case_id,
        &source.id,
        &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let fjall = persistence_source::runtime::open_source_read_only(case_root.path(), &source.id.0)
        .expect("open Android parser projection");
    let snapshot = fjall.snapshot();
    let parser_records = fjall
        .parser_list_by_family(
            &snapshot,
            &source.id.0,
            "android",
            None,
            ScanDirection::Forward,
            32,
        )
        .expect("read Android parser projection");
    assert_eq!(parser_records.records.len(), 9);
    assert!(parser_records.next_cursor.is_none());
    assert_eq!(source_manifest(case_root.path(), &source.id), before);
}

fn temporary_directory() -> tempfile::TempDir {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../output/repair-2026-11-13/android");
    fs::create_dir_all(&path).expect("create Android test directory");
    tempfile::tempdir_in(path).expect("create isolated Android fixture")
}

fn case_connection(
    case_id: &CaseId,
    root: &std::path::Path,
) -> persistence_sqlite::CaseWriteSession {
    let connection = persistence_sqlite::CaseWriteSession::open_or_create(&root.join("app.db"))
        .expect("open case database");
    connection.run_migrations().expect("run case migrations");
    CaseRepo::new(&connection)
        .create(&CaseMeta {
            id: case_id.clone(),
            name: "Android analysis".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .expect("create case");
    connection
}

#[test]
fn android_analysis_rejects_missing_generation_manifest_before_writing_results() {
    let case_root = temporary_directory();
    let evidence_root = temporary_directory();
    write_android_artifacts(evidence_root.path());
    let case_id = CaseId("case-android-missing-manifest".into());
    let mut connection = case_connection(&case_id, case_root.path());
    let source = register_source(
        &connection,
        &case_id,
        case_root.path(),
        evidence_root.path(),
    );
    let catalog = confirmed_analysis::catalog(
        &mut connection,
        case_root.path(),
        &case_id,
        &source.id,
        &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let generation = case_root
        .path()
        .join("sources")
        .join(&source.id.0)
        .join("source.fjall");
    fs::remove_file(
        generation.join(persistence_source::test_fixtures::SOURCE_GENERATION_MANIFEST_FILE),
    )
    .unwrap();
    let error = evidence_access::source_runtime::acquire_catalog_scope(
        &connection,
        case_root.path(),
        &catalog.capture.source,
    )
    .err()
    .expect("missing publication must fail");
    assert!(error.to_string().contains("manifest"), "{error:?}");
    let source_connection = persistence_source::SourceReadSession::open_registered(
        &connection,
        case_root.path(),
        &source.id,
    )
    .unwrap();
    let store = persistence_source::runtime::require_source_store(&source_connection).unwrap();
    let records = persistence_source::store::ParserRecordStore::from_read_handle(&store);
    assert!(records
        .list_by_family(
            &records.read_snapshot(),
            &source.id.0,
            "android",
            None,
            ScanDirection::Forward,
            100
        )
        .unwrap()
        .records
        .is_empty());
    let missing = domain::evidence_lineage::ReceiptRef::new(
        domain::evidence_lineage::ReceiptKind::SnapshotAnalysis,
        domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: case_id.0.clone(),
                source_id: source.id.0.clone(),
                revision: 1,
            },
            "missing",
        )
        .unwrap(),
        "missing",
    )
    .unwrap();
    assert!(get_source_android_device_info(
        &connection,
        case_root.path(),
        &case_id,
        &source.id,
        &missing,
    )
    .is_err());
    assert!(get_source_android_package_summary(
        &connection,
        case_root.path(),
        &case_id,
        &source.id,
        &missing,
        0,
        10,
        &AnalysisSourceReadRuntime::default()
    )
    .is_err());
}

fn source_manifest(
    root: &std::path::Path,
    source_id: &DataSourceId,
) -> persistence_source::store::SourceGenerationManifest {
    persistence_source::runtime::open_source_read_only(root, &source_id.0)
        .expect("open published Android source")
        .verify_source_generation_with_control(
            &source_id.0,
            &std::sync::atomic::AtomicBool::new(false),
            |_, _| {},
        )
        .expect("validate Android generation")
}

fn current_receipt(
    connection: &impl persistence_sqlite::CaseWriteAccess,
    case_id: &CaseId,
    source_id: &DataSourceId,
) -> domain::evidence_lineage::ReceiptRef {
    analysis_core::analysis_service::current_artifacts_receipt(connection, case_id, source_id)
        .unwrap()
}

fn register_source(
    case_connection: &impl persistence_sqlite::CaseWriteAccess,
    case_id: &CaseId,
    case_root: &std::path::Path,
    evidence_root: &std::path::Path,
) -> DataSource {
    let source = DataSource {
        id: DataSourceId("android-source".to_string()),
        name: "Android fixture".to_string(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence_root.to_path_buf(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source.id.0, Some("android"), None);
    storage.import_state = "pending".to_string();
    DataSourceRepo::new(case_connection)
        .insert_with_storage(case_id, &source, &storage)
        .expect("register source");

    let source_connection =
        persistence_source::SourceWriteSession::open_or_create(case_root, &source.id)
            .expect("open source database");
    persistence_source::repositories::DataSourceRepo::new(&source_connection)
        .upsert_source_local_metadata(case_id, &source)
        .expect("persist source metadata");
    drop(source_connection);
    source
}

fn write_android_artifacts(root: &std::path::Path) {
    let system = root.join("system");
    let settings = root.join("system/users/0");
    let package_dir = root.join("system");
    fs::create_dir_all(&system).expect("create system directory");
    fs::create_dir_all(&settings).expect("create settings directory");
    fs::create_dir_all(&package_dir).expect("create package directory");
    fs::write(
        system.join("build.prop"),
        "ro.product.model=Pixel Test\nro.product.manufacturer=Google\nro.build.version.release=15\nro.build.version.sdk=35\nro.build.id=AP3A\n",
    )
    .expect("write properties");
    fs::write(
        settings.join("settings_secure.xml"),
        "<settings><setting name=\"android_id\" value=\"abcdef0123456789\"/></settings>",
    )
    .expect("write settings");
    fs::write(
        settings.join("settings_global.xml"),
        "<settings><setting name=\"device_name\" value=\"Forensic Pixel\"/></settings>",
    )
    .expect("write global settings");
    fs::write(
        package_dir.join("packages.xml"),
        "<packages><package name=\"org.example.app\" codePath=\"/data/app/org.example.app\" version=\"42\" userId=\"10042\" it=\"18d3e123456\" ut=\"18d4e123456\"/></packages>",
    )
    .expect("write packages");
    fs::write(
        package_dir.join("packages.list"),
        "org.example.app 10042 0 /data/user/0/org.example.app\norg.example.listonly 10043 0 /data/user/0/org.example.listonly\n",
    )
    .expect("write packages list");
    fs::write(
        settings.join("package-restrictions.xml"),
        "<package-restrictions><pkg name=\"org.example.app\" installed=\"true\" enabled=\"2\"/></package-restrictions>",
    )
    .expect("write package restrictions");
}
