use prost::Message;
use transport::{imports, proto::meow::imports::v1 as wire};

fn request(
    path: &str,
    kind: wire::SourceKind,
    platform: wire::TargetPlatform,
) -> wire::ImportDataSourceRequest {
    wire::ImportDataSourceRequest {
        case_id: "case".into(),
        client_request_key: "request-1".into(),
        source_path: path.into(),
        source_kind: kind as i32,
        platform: platform as i32,
        profile: None,
    }
}

#[test]
fn import_requests_reject_invalid_source_paths_and_missing_identity() {
    for path in ["CON", r"\\.\PhysicalDrive0", r"\\?\C:\evidence.E01"] {
        let input = request(path, wire::SourceKind::Auto, wire::TargetPlatform::Windows);
        assert!(imports::validate_request(&input).is_err());
    }
    let mut input = request(
        "C:/evidence/disk.raw",
        wire::SourceKind::Auto,
        wire::TargetPlatform::Windows,
    );
    input.client_request_key.clear();
    assert!(imports::validate_request(&input).is_err());
    input.client_request_key = "request-1".into();
    input.case_id.clear();
    assert!(imports::validate_request(&input).is_err());
    input.case_id = "case".into();
    input.platform = wire::TargetPlatform::Unspecified as i32;
    assert!(imports::validate_request(&input).is_err());
    input.platform = i32::MAX;
    assert!(imports::validate_request(&input).is_err());
}

#[test]
fn explicit_source_kinds_require_their_supported_platform() {
    for path in [r"\\.\PhysicalDrive0", r"\\.\physicaldrive0"] {
        let input = request(
            path,
            wire::SourceKind::LocalDisk,
            wire::TargetPlatform::Windows,
        );
        let decoded =
            wire::ImportDataSourceRequest::decode(input.encode_to_vec().as_slice()).unwrap();
        assert!(imports::validate_request(&decoded).is_ok());
        let invalid = wire::ImportDataSourceRequest {
            platform: wire::TargetPlatform::Linux as i32,
            ..decoded
        };
        assert!(imports::validate_request(&invalid).is_err());
    }
    let input = request(
        "D:/cluster",
        wire::SourceKind::LinuxEvidenceSet,
        wire::TargetPlatform::Linux,
    );
    assert!(imports::validate_request(&input).is_ok());
    let invalid = wire::ImportDataSourceRequest {
        platform: wire::TargetPlatform::Windows as i32,
        ..input
    };
    assert!(imports::validate_request(&invalid).is_err());
}

#[test]
fn binary_local_disk_sizes_preserve_every_uint64_bit() {
    let encoded =
        imports::local_disks_response(Ok(vec![(7, r"\\.\PhysicalDrive7".into(), u64::MAX)]));
    let decoded = wire::ListLocalDisksResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::list_local_disks_response::Result::Value(value)) = decoded.result else {
        panic!("local disks response is required");
    };
    assert_eq!(value.items[0].size, u64::MAX);
    assert_eq!(value.items[0].disk_number, 7);
}

#[test]
fn accepted_import_response_preserves_original_job_and_optional_preparation_failure() {
    use domain::{
        import::ImportAcceptance,
        structure::{
            RunRecoveryCode, RunRecoveryFailure, RunRecoveryStage, RunReference, RunState,
        },
        JobId,
    };
    for issue in [
        None,
        Some(RunRecoveryFailure {
            stage: RunRecoveryStage::Preparation,
            code: RunRecoveryCode::ManifestWriteUnavailable,
        }),
    ] {
        let encoded = imports::import_response(Ok(ImportAcceptance {
            reference: RunReference {
                case_id: "case-a".into(),
                run_id: "original-run".into(),
                attempt_id: "original-attempt".into(),
                state: RunState::Interrupted,
            },
            job_id: JobId("original-job".into()),
            preparation_failure: issue.clone(),
        }));
        let decoded = wire::ImportDataSourceResponse::decode(encoded.as_slice()).unwrap();
        let Some(wire::import_data_source_response::Result::Value(value)) = decoded.result else {
            panic!("accepted identity is required");
        };
        assert_eq!(
            (
                value.case_id.as_str(),
                value.run_id.as_str(),
                value.attempt_id.as_str()
            ),
            ("case-a", "original-run", "original-attempt")
        );
        assert_eq!(decoded.job_id, "original-job");
        assert_eq!(decoded.preparation_failure.is_some(), issue.is_some());
        if let (Some(actual), Some(issue)) = (decoded.preparation_failure, issue) {
            assert_eq!(actual.code, issue.code.as_str());
            assert_eq!(actual.message, issue.message());
            assert!(actual.retryable);
        }
    }
}
