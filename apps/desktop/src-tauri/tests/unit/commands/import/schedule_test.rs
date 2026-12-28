use domain::DataSourcePlatform;
use transport::proto::meow::imports::v1::{ImportDataSourceRequest, SourceKind, TargetPlatform};

use app_services::import::{ImportAnalysisMode, ImportSettings};

use super::preparation::{import_platform, import_request};

#[test]
fn transport_platforms_map_to_domain_platforms() {
    let cases = [
        (TargetPlatform::Windows, DataSourcePlatform::Windows),
        (TargetPlatform::Linux, DataSourcePlatform::Linux),
        #[cfg(feature = "android")]
        (TargetPlatform::Android, DataSourcePlatform::Android),
    ];

    for (transport, domain) in cases {
        assert_eq!(
            import_platform(transport as i32).expect("supported platform"),
            domain
        );
    }
}

#[test]
#[cfg(not(feature = "android"))]
fn unavailable_android_import_is_rejected_before_source_access() {
    let error = import_platform(TargetPlatform::Android as i32).unwrap_err();
    assert_eq!(error.code, "UNSUPPORTED");
    assert_eq!(error.category, "unsupported");
}

#[test]
#[cfg(not(feature = "android"))]
fn disabled_android_service_does_not_register_an_import_job() {
    use app_services::import::{ImportError, ImportRequest, ImportService, ImportSourceKind};
    let directory = testing::fixtures::workspace();
    let active = app_services::cases::create_case(directory.path(), "Core", None).unwrap();
    let request = ImportRequest {
        client_request_key: "android-unavailable".into(),
        source_path: directory.path().join("missing.img").display().to_string(),
        source_kind: ImportSourceKind::Auto,
        platform: DataSourcePlatform::Android,
        profile: None,
        settings: ImportSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_import_workers: None,
            max_analysis_workers: None,
        },
    };
    assert!(matches!(
        ImportService::new().submit(&active, request),
        Err(ImportError::UnsupportedPlatform)
    ));
    let reader = app_services::cases::CaseReadSession::open(&active.db_path()).unwrap();
    assert!(app_services::tasks::get_jobs_from_db(&reader)
        .unwrap()
        .is_empty());
}

#[test]
fn missing_platform_fails_before_source_access() {
    assert!(import_platform(TargetPlatform::Unspecified as i32).is_err());
}

#[test]
fn retired_transport_platform_fails_before_source_access() {
    let request = ImportDataSourceRequest {
        case_id: "case".into(),
        client_request_key: "retired-platform".into(),
        source_path: "Z:/path-that-must-not-exist/retired-platform.E01".to_string(),
        source_kind: SourceKind::Auto as i32,
        platform: i32::MAX,
        profile: None,
    };
    let error = import_request(
        request,
        ImportSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_import_workers: None,
            max_analysis_workers: None,
        },
    )
    .expect_err("retired platform must fail before source access");
    assert_eq!(error.code, "UNSUPPORTED");
    assert_eq!(error.category, "unsupported");
}
