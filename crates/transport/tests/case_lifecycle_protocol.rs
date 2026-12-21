use chrono::{TimeZone, Utc};
use domain::{CaseId, CaseMeta};
use prost::Message;
use transport::{cases, proto::meow::cases::v1 as wire, CommandError};

fn case_meta() -> CaseMeta {
    CaseMeta {
        id: CaseId("case-1".into()),
        name: "取证案件".into(),
        number: Some(String::new()),
        examiner: None,
        notes: None,
        created_at: Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap(),
        updated_at: Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 1).unwrap(),
    }
}

#[test]
fn case_lifecycle_binary_preserves_metadata_and_optional_presence() {
    let created =
        wire::CreateCaseResponse::decode(cases::create_response(Ok(case_meta())).as_slice())
            .unwrap();
    let Some(wire::create_case_response::Result::Value(summary)) = created.result else {
        panic!("case creation must contain metadata");
    };
    assert_eq!(summary.id, "case-1");
    assert_eq!(summary.name, "取证案件");
    assert_eq!(summary.number.as_deref(), Some(""));
    assert!(summary.examiner.is_none());
    assert_eq!(summary.updated_at, "2026-12-07T12:00:01+00:00");
    let opened =
        wire::OpenCaseResponse::decode(cases::open_response(Ok(case_meta())).as_slice()).unwrap();
    assert!(
        matches!(opened.result, Some(wire::open_case_response::Result::Value(value)) if value == summary)
    );
}

#[test]
fn current_case_distinguishes_an_empty_session_and_an_error() {
    let absent =
        wire::GetCurrentCaseResponse::decode(cases::current_response(Ok(None)).as_slice()).unwrap();
    assert!(matches!(
        absent.result,
        Some(wire::get_current_case_response::Result::Value(
            wire::CurrentCase { current: None }
        ))
    ));
    let failed = wire::GetCurrentCaseResponse::decode(
        cases::current_response(Err(CommandError::conflict("case changed"))).as_slice(),
    )
    .unwrap();
    assert!(matches!(
        failed.result,
        Some(wire::get_current_case_response::Result::Error(error)) if error.message == "case changed"
    ));
}

#[test]
fn lifecycle_control_responses_preserve_completion_and_errors() {
    let closed = wire::CloseCaseResponse::decode(cases::close_response(Ok(())).as_slice()).unwrap();
    assert!(matches!(
        closed.result,
        Some(wire::close_case_response::Result::Value(_))
    ));
    let deleted =
        wire::DeleteCaseResponse::decode(cases::delete_response(Ok(())).as_slice()).unwrap();
    assert!(matches!(
        deleted.result,
        Some(wire::delete_case_response::Result::Value(_))
    ));
    let pending = wire::DeleteDataSourceResponse::decode(
        cases::delete_source_response(Ok(wire::DataSourceDeleted {
            cleanup_pending: true,
        }))
        .as_slice(),
    )
    .unwrap();
    assert!(
        matches!(pending.result, Some(wire::delete_data_source_response::Result::Value(value)) if value.cleanup_pending)
    );
    let source = wire::DeleteDataSourceResponse::decode(
        cases::delete_source_response(Err(CommandError::timeout("source still in use"))).as_slice(),
    )
    .unwrap();
    assert!(matches!(
        source.result,
        Some(wire::delete_data_source_response::Result::Error(error))
            if error.category == transport::proto::meow::common::v1::ErrorCategory::Timeout as i32
    ));
}

#[test]
fn lifecycle_required_inputs_fail_before_execution() {
    for invalid in ["", " \t", "C:\\cases\0other"] {
        assert!(cases::case_root(invalid.into()).is_err());
    }
    assert!(cases::case_name(" \n".into()).is_err());
    assert!(cases::source_id(" ".into()).is_err());
    assert_eq!(
        cases::case_root("C:\\cases\\案件".into()).unwrap(),
        std::path::PathBuf::from("C:\\cases\\案件"),
    );
}
