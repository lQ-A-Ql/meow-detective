#[path = "support/native_processing_fixture.rs"]
mod fixture;

#[path = "support/native_processing_progress.rs"]
mod progress;

use std::{path::PathBuf, sync::atomic::Ordering};

use domain::DataSourcePlatform;
use import_core::{
    import_analysis::ImportAnalysisMode,
    native_processing_service::{
        execute_native_processing, publish_processing_capability, NativeProcessingError,
        NativeProcessingKind, NativeProcessingResult,
    },
};
use persistence_source::repositories::{artifact_repo::ArtifactRepo, timeline_repo::TimelineRepo};
use persistence_sqlite::repositories::source_capability_repo::SourceCapabilityRepo;

use fixture::Fixture;

#[test]
fn unknown_guest_runs_graph_search_and_file_timeline_from_the_actual_catalog() {
    let mut fixture = Fixture::new();
    fixture.write("report.txt", b"actual unknown guest document\n");
    fixture.import(DataSourcePlatform::Linux);
    fixture.set_platform(DataSourcePlatform::Unknown);
    let graph = fixture.run(NativeProcessingKind::Graph).unwrap();
    assert_eq!(graph.platform, DataSourcePlatform::Unknown);
    assert!(graph.counts.graph_nodes > 0);
    assert_eq!(graph.counts.artifact_records, 0);
    assert_eq!(graph.counts.timeline_records, 0);
    assert_capability_publication(&fixture, &graph, "graph", "ready");
    let search = fixture.run(NativeProcessingKind::Search).unwrap();
    assert_eq!(
        search.counts.indexed_documents,
        search.counts.catalog_records
    );
    assert!(search.counts.indexed_documents > 0);
    let index_dir = source_kernel::source_db::registered_source_index_dir(
        &fixture.conn,
        &fixture.case_root,
        &fixture.source().id,
    )
    .unwrap();
    let index = search::SearchIndex::open(&index_dir).unwrap();
    assert_eq!(
        index.document_count().unwrap(),
        search.counts.indexed_documents
    );
    assert_capability_publication(&fixture, &search, "search", "ready");
    let timeline = fixture.run(NativeProcessingKind::Timeline).unwrap();
    assert_eq!(
        timeline.details["projectionPolicy"]["workspaceKiB"],
        import_core::native_processing_service::TimelineProjectionPolicy::default().workspace_kib
    );
    let conn = fixture.source_connection();
    assert!(timeline.counts.timeline_records > 0);
    assert_eq!(
        TimelineRepo::new(&conn).count().unwrap(),
        timeline.counts.timeline_records
    );
    assert_eq!(
        graph.manifest.catalog.immutable_data_digest,
        timeline.manifest.catalog.immutable_data_digest
    );
    assert_capability_publication(&fixture, &timeline, "timeline", "ready");
    fixture.assert_no_phase_records();
}

#[test]
fn platform_reads_registered_unknown_without_claiming_a_detected_guest() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"published metadata\n");
    fixture.import(DataSourcePlatform::Linux);
    fixture.set_platform(DataSourcePlatform::Unknown);
    let result = fixture.run(NativeProcessingKind::Platform).unwrap();
    assert_eq!(result.platform, DataSourcePlatform::Unknown);
    assert_eq!(result.details["platform"], "unknown");
    assert_eq!(result.details["detector"], "registered-source-platform");
    assert!(result.is_complete());
    assert_eq!(result.counts.artifact_records, 0);
    assert_eq!(result.counts.timeline_records, 0);
    assert_capability_publication(&fixture, &result, "platformFacts", "notApplicable");
    fixture.assert_no_phase_records();
}

#[test]
fn unknown_guest_rejects_host_artifacts_email_and_android_independently() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"not a guest identity\n");
    fixture.import(DataSourcePlatform::Linux);
    fixture.set_platform(DataSourcePlatform::Unknown);
    for kind in [
        NativeProcessingKind::Artifacts,
        NativeProcessingKind::Email,
        NativeProcessingKind::Android,
    ] {
        assert!(
            matches!(fixture.run(kind), Err(NativeProcessingError::UnsupportedInput { kind: rejected }) if rejected == kind)
        );
    }
    fixture.assert_no_phase_records();
}

#[test]
fn linux_artifacts_persist_real_system_and_command_parser_records_without_search() {
    let mut fixture = Fixture::new();
    fixture.write(
        "etc/os-release",
        b"NAME=\"Native Test Linux\"\nID=native-test\nVERSION_ID=\"12\"\n",
    );
    fixture.write("etc/hostname", b"native-processing-host\n");
    fixture.write("home/analyst/.bash_history", b"whoami\nls -la /var/log\n");
    fixture.import(DataSourcePlatform::Linux);
    let mut request = fixture.request(NativeProcessingKind::Artifacts);
    request.max_workers = Some(1);
    let result = execute_native_processing(request).unwrap();
    let conn = fixture.source_connection();
    let records = ArtifactRepo::new(&conn).list_by_family(None).unwrap();
    assert!(!records.is_empty());
    assert_eq!(result.counts.artifact_records, records.len() as u64);
    let manifest = result
        .manifest
        .record_sets
        .iter()
        .find(|record_set| record_set.collection == "artifacts")
        .unwrap();
    assert_eq!(manifest.record_count, records.len() as u64);
    assert_eq!(
        manifest.producer_policy,
        analysis_core::analysis_service::analysis_extraction_policy_identity()
    );
    assert_eq!(manifest.records_sha256.len(), 64);
    let output = serde_json::to_string(&records).unwrap();
    assert!(output.contains("Native Test Linux"));
    assert!(output.contains("whoami"));
    assert!(result.counts.scanned_inputs > 0);
    let index = source_kernel::source_db::registered_source_index_dir(
        &fixture.conn,
        &fixture.case_root,
        &fixture.source().id,
    )
    .unwrap();
    assert!(!index.exists());
    fixture.assert_no_phase_records();
}

#[test]
fn email_uses_real_eml_and_mbox_parsers_and_keeps_their_stored_message_fields() {
    let mut fixture = Fixture::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/email");
    fixture.write(
        "Mail/plain.eml",
        &std::fs::read(root.join("plain.eml")).unwrap(),
    );
    fixture.write(
        "Mail/simple.mbox",
        &std::fs::read(root.join("simple.mbox")).unwrap(),
    );
    fixture.import(DataSourcePlatform::Windows);
    let result = fixture.run(NativeProcessingKind::Email).unwrap();
    let conn = fixture.source_connection();
    let messages = ArtifactRepo::new(&conn)
        .list_by_family(Some("EmailMessage"))
        .unwrap();
    assert!(messages.len() >= 3);
    let text = serde_json::to_string(&messages).unwrap();
    for value in [
        "Hello from the lab",
        "First mbox message",
        "alice@example.com",
    ] {
        assert!(text.contains(value), "{value}");
    }
    assert!(result.counts.artifact_records >= messages.len() as u64);
    assert_eq!(result.counts.graph_nodes, 0);
    fixture.assert_no_phase_records();
}

#[test]
fn artifacts_keeps_windows_email_family_when_running_the_production_category_group() {
    let mut fixture = Fixture::new();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/email/plain.eml");
    fixture.write("Mail/plain.eml", &std::fs::read(path).unwrap());
    fixture.import(DataSourcePlatform::Windows);
    let result = fixture.run(NativeProcessingKind::Artifacts).unwrap();
    let conn = fixture.source_connection();
    assert_eq!(
        ArtifactRepo::new(&conn)
            .count_for_family(Some("EmailMessage"))
            .unwrap(),
        1
    );
    assert!(result.counts.artifact_records >= 1);
    fixture.assert_no_phase_records();
}

#[test]
fn android_uses_its_native_device_package_records_without_host_artifact_dispatch() {
    let mut fixture = Fixture::new();
    fixture.write("system/build.prop", b"ro.product.model=Native Model\nro.build.version.release=14\nro.build.version.sdk=34\nro.product.manufacturer=Native Lab\n");
    fixture.write("data/system/packages.list", b"com.native.example 10001 0 /data/user/0/com.native.example default:targetSdkVersion=34 none 0 0 0 @system\n");
    fixture.import(DataSourcePlatform::Android);
    assert!(matches!(
        fixture.run(NativeProcessingKind::Artifacts),
        Err(NativeProcessingError::UnsupportedInput { .. })
    ));
    let result = fixture.run(NativeProcessingKind::Android).unwrap();
    assert!(result.counts.parser_records > 0);
    assert_eq!(
        result.manifest.record_sets[0].record_count,
        result.counts.parser_records
    );
    assert_eq!(
        result.manifest.record_sets[0].producer_policy,
        "android.system-packages.v1"
    );
    let info = analysis_core::analysis_service::get_source_android_device_info(
        &fixture.conn,
        &fixture.case_root,
        &fixture.case_id,
        &fixture.source().id,
    )
    .unwrap();
    assert!(serde_json::to_string(&info)
        .unwrap()
        .contains("Native Model"));
    fixture.assert_no_phase_records();
}

#[test]
fn search_content_mode_reads_actual_source_bytes_into_the_content_index() {
    let mut fixture = Fixture::new();
    fixture.write(
        "report.txt",
        b"contentoracleopensearch native processing evidence\n",
    );
    fixture.import(DataSourcePlatform::Linux);
    let mut request = fixture.request(NativeProcessingKind::Search);
    request.analysis_mode = ImportAnalysisMode::FullContent;
    request.max_workers = Some(1);
    let result = execute_native_processing(request).unwrap();
    let metadata = source_kernel::source_db::registered_source_index_dir(
        &fixture.conn,
        &fixture.case_root,
        &fixture.source().id,
    )
    .unwrap();
    let index = search::SearchIndex::open(&source_kernel::source_db::source_content_index_dir(
        &metadata,
    ))
    .unwrap();
    let hits = index.search("contentoracleopensearch", 10).unwrap();
    assert!(hits.total_count > 0);
    assert_eq!(result.details["content"]["indexedCount"], 1);
    fixture.assert_no_phase_records();
}

#[test]
fn cancellation_is_reported_before_any_processing_records_are_written() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"cancellable source\n");
    fixture.import(DataSourcePlatform::Linux);
    fixture.cancel.store(true, Ordering::Release);
    for kind in [
        NativeProcessingKind::Graph,
        NativeProcessingKind::Platform,
        NativeProcessingKind::Artifacts,
        NativeProcessingKind::Search,
        NativeProcessingKind::Timeline,
    ] {
        assert!(matches!(
            fixture.run(kind),
            Err(NativeProcessingError::Cancelled)
        ));
    }
    fixture.assert_no_phase_records();
}

#[test]
fn cross_case_and_foreign_database_roots_are_rejected_before_processing() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"scoped source\n");
    fixture.import(DataSourcePlatform::Linux);
    let foreign = domain::CaseId("other-case".into());
    let mut request = fixture.request(NativeProcessingKind::Graph);
    request.case_id = &foreign;
    assert!(matches!(
        execute_native_processing(request),
        Err(NativeProcessingError::SourceScope)
    ));
    let mut request = fixture.request(NativeProcessingKind::Graph);
    request.case_root = fixture.root.path();
    assert!(execute_native_processing(request).is_err());
    fixture.assert_no_phase_records();
}

#[test]
fn a_caller_transaction_cannot_capture_independent_processing_writes() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"source transaction\n");
    fixture.import(DataSourcePlatform::Linux);
    let tx = fixture.conn.unchecked_transaction().unwrap();
    assert!(matches!(
        fixture.run(NativeProcessingKind::Graph),
        Err(NativeProcessingError::ActiveTransaction)
    ));
    tx.rollback().unwrap();
    fixture.assert_no_phase_records();
}

#[test]
fn result_manifest_reopens_the_actual_published_catalog_and_retains_revision_identity() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"retained identity\n");
    fixture.import(DataSourcePlatform::Linux);
    let result = fixture.run(NativeProcessingKind::Graph).unwrap();
    let native = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source().id.0,
    )
    .unwrap();
    assert_eq!(
        native
            .verified_catalog_manifest(&fixture.source().id.0, &fixture.cancel)
            .unwrap(),
        result.manifest.catalog
    );
    assert_eq!(result.source_revision.source_id, fixture.source().id.0);
    assert_eq!(result.manifest.summary_sha256.len(), 64);
    assert!(!serde_json::to_string(&result)
        .unwrap()
        .contains(fixture.case_root.to_str().unwrap()));
    fixture.assert_no_phase_records();
}

#[test]
fn corrupt_wtmp_preserves_real_diagnostics_and_has_incomplete_processing() {
    let mut fixture = Fixture::new();
    fixture.write("var/log/wtmp", &[0xff; 384]);
    fixture.write("home/analyst/.bash_history", b"whoami\n");
    fixture.import(DataSourcePlatform::Linux);
    let result = fixture.run(NativeProcessingKind::Artifacts).unwrap();
    assert!(result.counts.failed_inputs > 0);
    assert!(!result.is_complete());
    assert!(result
        .diagnostics
        .iter()
        .any(|warning| warning.contains("wtmp parse failed")));
    let stored: NativeProcessingResult =
        serde_json::from_value(serde_json::to_value(&result).unwrap()).unwrap();
    assert!(!stored.is_complete());
    assert_eq!(stored.counts, result.counts);
    assert_eq!(stored.manifest, result.manifest);
    assert_eq!(stored.source_revision, result.source_revision);
    assert_eq!(stored.platform, DataSourcePlatform::Linux);
    let source = fixture.source_connection();
    let records = ArtifactRepo::new(&source).list_by_family(None).unwrap();
    assert!(serde_json::to_string(&records).unwrap().contains("whoami"));
    assert_capability_publication(&fixture, &result, "artifacts", "partial");
    fixture.assert_no_phase_records();
}

#[test]
fn binary_search_skip_and_no_artifact_candidates_keep_processing_complete() {
    let mut fixture = Fixture::new();
    fixture.write("data.bin", &[0; 512]);
    fixture.import(DataSourcePlatform::Windows);
    let artifacts = fixture.run(NativeProcessingKind::Artifacts).unwrap();
    assert!(artifacts.is_complete());
    assert_eq!(artifacts.counts.scanned_inputs, 0);
    assert_capability_publication(&fixture, &artifacts, "artifacts", "ready");
    let mut request = fixture.request(NativeProcessingKind::Search);
    request.analysis_mode = ImportAnalysisMode::FullContent;
    let result = execute_native_processing(request).unwrap();
    assert_eq!(result.details["content"]["indexedCount"], 0);
    assert_eq!(result.details["content"]["skippedCount"], 1);
    assert!(result.is_complete());
    let stored: NativeProcessingResult =
        serde_json::from_value(serde_json::to_value(&result).unwrap()).unwrap();
    assert!(stored.is_complete());
    assert_eq!(stored.platform, DataSourcePlatform::Windows);
    assert_capability_publication(&fixture, &result, "search", "ready");
    fixture.assert_no_phase_records();
}

#[test]
fn actual_processing_results_deserialize_only_canonical_platform_strings() {
    let mut fixture = Fixture::new();
    fixture.write("readme.txt", b"canonical persisted platform\n");
    fixture.import(DataSourcePlatform::Linux);
    for platform in [
        DataSourcePlatform::Windows,
        DataSourcePlatform::Linux,
        DataSourcePlatform::Android,
        DataSourcePlatform::Unknown,
    ] {
        fixture.set_platform(platform);
        let result = fixture.run(NativeProcessingKind::Platform).unwrap();
        let value = serde_json::to_value(&result).unwrap();
        let stored: NativeProcessingResult = serde_json::from_value(value).unwrap();
        assert_eq!(stored.platform, platform);
        assert!(stored.is_complete());
        assert_eq!(stored.details["detector"], "registered-source-platform");
        assert_capability_publication(
            &fixture,
            &stored,
            "platformFacts",
            if platform == DataSourcePlatform::Unknown {
                "notApplicable"
            } else {
                "ready"
            },
        );
    }
    let result = fixture.run(NativeProcessingKind::Platform).unwrap();
    for invalid in ["", "Linux", " linux ", "macos"] {
        let mut value = serde_json::to_value(&result).unwrap();
        value["platform"] = invalid.into();
        assert!(serde_json::from_value::<NativeProcessingResult>(value).is_err());
    }
    fixture.assert_no_phase_records();
}

fn assert_capability_publication(
    fixture: &Fixture,
    result: &NativeProcessingResult,
    capability: &str,
    state: &str,
) {
    let repository = SourceCapabilityRepo::new(&fixture.conn);
    let case_id = &result.source_revision.case_id;
    let source_id = &result.source_revision.source_id;
    let previous = repository.get(case_id, source_id, capability).unwrap();
    for commit in [false, true] {
        let transaction = fixture.conn.unchecked_transaction().unwrap();
        publish_processing_capability(&transaction, result, None).unwrap();
        let published = SourceCapabilityRepo::new(&transaction)
            .get(case_id, source_id, capability)
            .unwrap()
            .unwrap();
        assert_eq!(published.case_id, fixture.case_id.0);
        assert_eq!(published.data_source_id, fixture.source().id.0);
        assert_eq!(published.capability, capability);
        assert_eq!(published.state, state);
        assert_eq!(published.derived, 0);
        assert_eq!(published.phase.as_deref(), Some("done"));
        assert_eq!(
            published.progress_done,
            i64::try_from(result.counts.scanned_inputs).unwrap()
        );
        assert_eq!(published.progress_total, Some(published.progress_done));
        assert_eq!(published.detail, None);
        assert_eq!(published.error_code, None);
        if commit {
            transaction.commit().unwrap();
            assert_eq!(
                repository.get(case_id, source_id, capability).unwrap(),
                Some(published)
            );
        } else {
            transaction.rollback().unwrap();
            assert_eq!(
                repository.get(case_id, source_id, capability).unwrap(),
                previous
            );
        }
    }
}
