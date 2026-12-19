use std::collections::BTreeSet;

use domain::structure::{
    AcquisitionId, InputCaptureBinding, ReadPriority, SourceCaptureRef, SourceRevisionRef,
    StructureGoal, StructureImportAnalysisMode, StructureImportOptions,
    StructureImportOptionsError, StructureImportSetMember, StructureInputRef, StructureIntakeRef,
    StructureResourcePolicy, StructureSourceImportOptions, StructureSubmission,
    StructureSubmissionError, VersionSelection,
};
use domain::{DataSourceKind, DataSourcePlatform};
use serde_json::{json, Value};

fn source(id: &str, index: u32) -> StructureSourceImportOptions {
    StructureSourceImportOptions {
        source_id: id.into(),
        source_kind: DataSourceKind::Raw,
        platform: DataSourcePlatform::Linux,
        profile: Some("complete-linux".into()),
        import_set: Some(StructureImportSetMember {
            id: "set-a".into(),
            index,
            count: 2,
        }),
    }
}

fn submission() -> StructureSubmission {
    StructureSubmission {
        case_id: "case-a".into(),
        inputs: ["source-a", "source-b"]
            .into_iter()
            .map(|id| StructureInputRef::Intake {
                intake: StructureIntakeRef {
                    case_id: "case-a".into(),
                    ticket_id: format!("ticket-{id}"),
                    source_id: id.into(),
                    acquisition_id: AcquisitionId::new(format!("capture-{id}")).unwrap(),
                },
            })
            .collect(),
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: StructureResourcePolicy {
            bytes: 32 * 1024 * 1024,
            readers: 2,
            handles: 4,
            cpu: 2,
            io_domains: 1,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 32,
            page_rows: 128,
            page_bytes: 4096,
        },
        adapter_hints: BTreeSet::new(),
        import_options: Some(StructureImportOptions {
            sources: vec![source("source-a", 0), source("source-b", 1)],
            analysis_mode: StructureImportAnalysisMode::BudgetedContent,
            max_import_workers: Some(1),
            max_analysis_workers: Some(4),
        }),
    }
}

fn rejects(value: Value) {
    assert!(serde_json::from_value::<StructureSubmission>(value).is_err());
}

#[test]
fn import_settings_round_trip_with_existing_source_platform_and_analysis_values() {
    for (mode, wire) in [
        (StructureImportAnalysisMode::MetadataOnly, "metadataOnly"),
        (
            StructureImportAnalysisMode::BudgetedContent,
            "budgetedContent",
        ),
        (StructureImportAnalysisMode::FullContent, "fullContent"),
    ] {
        assert_eq!(mode.as_str(), wire);
        assert_eq!(
            mode.allows_content(),
            mode != StructureImportAnalysisMode::MetadataOnly
        );
        let mut original = submission();
        let options = original.import_options.as_mut().unwrap();
        options.analysis_mode = mode;
        options.sources[1].source_kind = DataSourceKind::E01;
        original.validate().unwrap();
        let value = serde_json::to_value(&original).unwrap();
        assert_eq!(value["importOptions"]["analysisMode"], wire);
        assert_eq!(value["importOptions"]["maxImportWorkers"], 1);
        assert_eq!(value["importOptions"]["maxAnalysisWorkers"], 4);
        assert_eq!(
            value["importOptions"]["sources"][1],
            json!({
                "sourceId": "source-b",
                "sourceKind": "E01",
                "platform": "linux",
                "profile": "complete-linux",
                "importSet": {"id": "set-a", "index": 1, "count": 2},
            })
        );
        let restored: StructureSubmission = serde_json::from_value(value).unwrap();
        assert_eq!(restored, original);
        assert_eq!(
            restored.fingerprint().unwrap(),
            original.fingerprint().unwrap()
        );
    }
}

#[test]
fn registered_range_requests_omit_import_options_and_retain_their_identity() {
    let mut range = submission();
    range.import_options = None;
    let captures = ["source-a", "source-b"]
        .into_iter()
        .map(|source_id| InputCaptureBinding {
            ticket_id: format!("ticket-{source_id}"),
            capture: SourceCaptureRef::new(
                SourceRevisionRef {
                    case_id: "case-a".into(),
                    source_id: source_id.into(),
                    revision: 1,
                },
                AcquisitionId::new(format!("capture-{source_id}")).unwrap(),
            )
            .unwrap(),
        })
        .collect::<Vec<_>>();
    let request = range.bind_captures(&captures).unwrap();
    let registered = StructureSubmission::from_registered(&request).unwrap();
    assert!(registered.import_options.is_none());
    let encoded = serde_json::to_value(&registered).unwrap();
    assert!(encoded.get("importOptions").is_none());
    let restored: StructureSubmission = serde_json::from_value(encoded).unwrap();
    assert_eq!(restored, registered);
    assert_eq!(
        restored.fingerprint().unwrap(),
        registered.fingerprint().unwrap()
    );
    assert_eq!(restored.bind_captures(&[]).unwrap(), request);
    let mut with_null = serde_json::to_value(&registered).unwrap();
    with_null["importOptions"] = Value::Null;
    let restored: StructureSubmission = serde_json::from_value(with_null).unwrap();
    assert_eq!(
        restored.fingerprint().unwrap(),
        registered.fingerprint().unwrap()
    );
}

#[test]
fn input_and_import_source_order_preserve_the_same_persistent_request() {
    let original = submission();
    let mut reordered = original.clone();
    reordered.inputs.reverse();
    reordered.import_options.as_mut().unwrap().sources.reverse();
    assert_eq!(original.identity().unwrap(), reordered.identity().unwrap());
    assert_eq!(
        original.canonicalized().unwrap(),
        reordered.canonicalized().unwrap()
    );
    assert_eq!(
        original.fingerprint().unwrap(),
        reordered.fingerprint().unwrap()
    );
}

#[test]
fn each_persisted_import_setting_participates_in_the_submission_fingerprint() {
    let original = submission();
    let expected = original.fingerprint().unwrap();
    let mut variants = vec![original.clone(); 9];
    variants[0].import_options.as_mut().unwrap().analysis_mode =
        StructureImportAnalysisMode::FullContent;
    variants[1]
        .import_options
        .as_mut()
        .unwrap()
        .max_analysis_workers = Some(3);
    variants[2].import_options.as_mut().unwrap().sources[0].profile = Some("different".into());
    variants[3].import_options.as_mut().unwrap().sources[0].source_kind = DataSourceKind::E01;
    for member in &mut variants[4].import_options.as_mut().unwrap().sources {
        member.import_set.as_mut().unwrap().id = "set-b".into();
    }
    for member in &mut variants[5].import_options.as_mut().unwrap().sources {
        let index = &mut member.import_set.as_mut().unwrap().index;
        *index = 1 - *index;
    }
    for member in &mut variants[6].import_options.as_mut().unwrap().sources {
        member.import_set = None;
        member.platform = DataSourcePlatform::Windows;
    }
    variants[7].import_options = None;
    variants[8]
        .import_options
        .as_mut()
        .unwrap()
        .max_import_workers = Some(2);
    for variant in variants {
        variant.validate().unwrap();
        assert_ne!(variant.fingerprint().unwrap(), expected);
    }
}

#[test]
fn optional_profile_and_worker_limits_keep_absence_and_maximum_values() {
    let mut original = submission();
    let options = original.import_options.as_mut().unwrap();
    options.max_import_workers = None;
    options.max_analysis_workers = None;
    for source in &mut options.sources {
        source.profile = None;
        source.import_set = None;
    }
    let encoded = serde_json::to_value(&original).unwrap();
    assert!(encoded["importOptions"].get("maxImportWorkers").is_none());
    assert!(encoded["importOptions"].get("maxAnalysisWorkers").is_none());
    assert!(encoded["importOptions"]["sources"][0]
        .get("profile")
        .is_none());
    assert!(encoded["importOptions"]["sources"][0]
        .get("importSet")
        .is_none());
    assert_eq!(
        serde_json::from_value::<StructureSubmission>(encoded).unwrap(),
        original
    );
    original
        .import_options
        .as_mut()
        .unwrap()
        .max_analysis_workers = Some(u32::MAX);
    original.import_options.as_mut().unwrap().max_import_workers = Some(u32::MAX);
    let restored: StructureSubmission =
        serde_json::from_slice(&serde_json::to_vec(&original).unwrap()).unwrap();
    let options = restored.import_options.unwrap();
    assert_eq!(options.max_analysis_workers, Some(u32::MAX));
    assert_eq!(options.max_import_workers, Some(u32::MAX));
}

#[test]
fn import_sources_must_be_unique_and_belong_to_the_actual_submission_inputs() {
    let original = submission();
    let mut invalid = original.clone();
    invalid.import_options.as_mut().unwrap().sources[0].source_id = "foreign".into();
    assert!(matches!(
        invalid.validate(),
        Err(StructureSubmissionError::ImportOptions(
            StructureImportOptionsError::InputScope
        ))
    ));
    rejects(serde_json::to_value(invalid).unwrap());
    let mut invalid = original.clone();
    let duplicate = invalid.import_options.as_ref().unwrap().sources[0].clone();
    invalid
        .import_options
        .as_mut()
        .unwrap()
        .sources
        .push(duplicate);
    assert!(matches!(
        invalid.validate(),
        Err(StructureSubmissionError::ImportOptions(
            StructureImportOptionsError::DuplicateSource
        ))
    ));
    rejects(serde_json::to_value(invalid).unwrap());
    let mut subset = original;
    subset.import_options.as_mut().unwrap().sources.truncate(1);
    subset.import_options.as_mut().unwrap().sources[0].import_set = None;
    subset.validate().unwrap();
}

#[test]
fn import_sets_require_complete_unique_indices_and_consistent_member_counts() {
    let original = serde_json::to_value(submission()).unwrap();
    for (pointer, value) in [
        ("/importOptions/sources/0/importSet/count", json!(0)),
        ("/importOptions/sources/1/importSet/count", json!(3)),
        ("/importOptions/sources/1/importSet/index", json!(0)),
        ("/importOptions/sources/0/importSet/index", json!(2)),
        ("/importOptions/sources/0/importSet/id", json!("")),
        ("/importOptions/sources/0/importSet/id", json!("bad\nid")),
        ("/importOptions/sources/0/importSet/index", json!(-1)),
        ("/importOptions/sources/0/importSet/count", json!(1.5)),
    ] {
        let mut invalid = original.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        rejects(invalid);
    }
    let mut incomplete = original.clone();
    incomplete["importOptions"]["sources"]
        .as_array_mut()
        .unwrap()
        .pop();
    rejects(incomplete);
    let mut separate = submission();
    for member in &mut separate.import_options.as_mut().unwrap().sources {
        member.import_set = Some(StructureImportSetMember {
            id: member.source_id.clone(),
            index: 0,
            count: 1,
        });
    }
    separate.validate().unwrap();
    assert_eq!(
        serde_json::from_value::<StructureSubmission>(serde_json::to_value(&separate).unwrap())
            .unwrap(),
        separate
    );
}

#[test]
fn platform_admission_preserves_local_disk_android_and_linux_set_boundaries() {
    for (kind, platform) in [
        (DataSourceKind::LocalDisk, DataSourcePlatform::Windows),
        (DataSourceKind::AndroidSparse, DataSourcePlatform::Android),
        (DataSourceKind::LogicalDirectory, DataSourcePlatform::Linux),
        (DataSourceKind::LogicalArchive, DataSourcePlatform::Windows),
        (DataSourceKind::NestedRange, DataSourcePlatform::Windows),
    ] {
        let mut valid = submission();
        let options = valid.import_options.as_mut().unwrap();
        options.sources.truncate(1);
        options.sources[0].import_set = None;
        options.sources[0].source_kind = kind.clone();
        options.sources[0].platform = platform;
        valid.validate().unwrap();
        let restored: StructureSubmission =
            serde_json::from_value(serde_json::to_value(&valid).unwrap()).unwrap();
        assert_eq!(restored, valid);
        if matches!(
            kind,
            DataSourceKind::LocalDisk | DataSourceKind::AndroidSparse
        ) {
            valid.import_options.as_mut().unwrap().sources[0].platform = DataSourcePlatform::Linux;
            rejects(serde_json::to_value(valid).unwrap());
        }
    }
    let original = serde_json::to_value(submission()).unwrap();
    for platform in ["unknown", "macos", ""] {
        let mut invalid = original.clone();
        invalid["importOptions"]["sources"][0]["platform"] = platform.into();
        rejects(invalid);
    }
    let mut invalid = original;
    invalid["importOptions"]["sources"][0]["platform"] = "windows".into();
    rejects(invalid);
    let mut invalid = submission();
    invalid.import_options.as_mut().unwrap().sources[0].platform = DataSourcePlatform::Unknown;
    assert!(invalid.validate().is_err());
}

#[test]
fn malformed_import_settings_and_host_path_fields_fail_during_deserialization() {
    let original = serde_json::to_value(submission()).unwrap();
    for pointer in [
        "/importOptions",
        "/importOptions/sources/0",
        "/importOptions/sources/0/importSet",
    ] {
        let mut invalid = original.clone();
        invalid
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("sourcePath".into(), json!("unauthorized-host-path"));
        rejects(invalid);
    }
    for (pointer, value) in [
        ("/importOptions/analysisMode", json!("unknown")),
        ("/importOptions/maxImportWorkers", json!(0)),
        ("/importOptions/maxImportWorkers", json!(4_294_967_296_u64)),
        ("/importOptions/maxImportWorkers", json!(-1)),
        ("/importOptions/maxImportWorkers", json!(1.5)),
        ("/importOptions/maxAnalysisWorkers", json!(0)),
        (
            "/importOptions/maxAnalysisWorkers",
            json!(4_294_967_296_u64),
        ),
        ("/importOptions/maxAnalysisWorkers", json!(-1)),
        ("/importOptions/maxAnalysisWorkers", json!(1.5)),
        ("/importOptions/sources", json!([])),
        ("/importOptions/sources/0/sourceId", json!(" ")),
        ("/importOptions/sources/0/sourceKind", json!("unknown")),
        ("/importOptions/sources/0/profile", json!(" ")),
        (
            "/importOptions/sources/0/profile",
            json!("invalid\0profile"),
        ),
    ] {
        let mut invalid = original.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        rejects(invalid);
    }
    let mut missing_mode = original;
    missing_mode["importOptions"]
        .as_object_mut()
        .unwrap()
        .remove("analysisMode");
    rejects(missing_mode);
}
