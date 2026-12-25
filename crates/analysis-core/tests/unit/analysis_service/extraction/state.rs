use super::*;
use crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION;
use chrono::Utc;
use domain::{Artifact, ArtifactId, FileEntryId};
use persistence_source::repositories::AnalysisScanRepo;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::SourceReadAccess;
use std::collections::BTreeMap;

crate::native_source_test_support!();

fn native_source() -> test_support::NativeSourceFixture {
    test_support::NativeSourceFixture::new("source-linux", "case-analysis")
}

#[test]
fn informational_warning_without_candidates_reports_not_found() {
    let fixture = native_source();
    let capability =
        crate::analysis_service::capability::find_capability("LinuxSystemConfig").unwrap();
    let mut state = ExtractionState::new(&[capability]);
    state.record_informational_warning(
        capability,
        "timezone not determined, timestamps interpreted as UTC".into(),
    );
    let dto = state.into_dto(
        stored_count(&fixture.connection),
        "2026-11-29T00:00:00Z".into(),
    );
    assert_eq!(dto.status, AnalysisParseStatusDto::NotFound);
    assert_eq!(dto.sections[0].status, AnalysisParseStatusDto::NotFound);
    assert_eq!(dto.warnings.len(), 1);
    assert_eq!(dto.scanned_count, 0);
}

#[test]
fn actual_read_failure_without_candidates_reports_failed() {
    let fixture = native_source();
    let capability =
        crate::analysis_service::capability::find_capability("LinuxSystemConfig").unwrap();
    let error = std::fs::File::open(fixture.source_dir.join("missing-evidence")).unwrap_err();
    let mut state = ExtractionState::new(&[capability]);
    state.record_retryable_failure(capability, error.to_string());
    assert_eq!(state.retryable_failure_count, 1);
    let dto = state.into_dto(
        stored_count(&fixture.connection),
        "2026-11-29T00:00:00Z".into(),
    );
    assert_eq!(dto.status, AnalysisParseStatusDto::Failed);
    assert_eq!(dto.sections[0].status, AnalysisParseStatusDto::Failed);
}

fn warning_artifact(source_object_id: &FileEntryId) -> Artifact {
    Artifact {
        id: ArtifactId(uuid::Uuid::new_v4().to_string()),
        family: "LinuxWebFinding".to_string(),
        title: "finding".to_string(),
        summary: "summary".to_string(),
        source_object_id: Some(source_object_id.clone()),
        extractor_id: Some("analysis".to_string()),
        extractor_version: Some(ANALYSIS_EXTRACTOR_VERSION.to_string()),
        confidence: None,
        source_attribution: None,
        created_at: Utc::now(),
        attrs: BTreeMap::new(),
    }
}

#[test]
fn persisted_warning_with_artifact_records_complete_observation() {
    let fixture = native_source();
    let conn = &fixture.connection;
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    let mut state = ExtractionState::new(&[capability]);

    let candidate = EvidenceCandidate {
        file_id: FileEntryId("web-1".to_string()),
        data_source_id: "source-linux".to_string(),
        partition_index: None,
        path: "var/www/html/index.php".to_string(),
        size: 32,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "test:web-1".to_string(),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "File".to_string(),
        parser: "XFS".to_string(),
        category: crate::analysis_service::capability::LINUX_UMBRELLA_KEY.to_string(),
    };
    state.record_persisted_outcome(
        capability,
        &candidate,
        PersistedExtractionOutcome {
            artifact_count: 1,
            timeline_event_count: 0,
            warnings: vec!["deterministic parser warning".to_string()],
            output_digest: "a".repeat(64),
            diagnostic_counts: Default::default(),
        },
    );

    let diagnostic_count =
        persistence_source::test_fixtures::count_diagnostic_analysis_checkpoints(conn)
            .expect("count diagnostic checkpoints");
    assert_eq!(diagnostic_count, 0);
    assert_eq!(state.complete_scans.len(), 1);
    assert_eq!(state.complete_scans[0].artifact_count, 1);
}

#[test]
fn checkpoint_replay_preserves_section_counts_and_warnings() {
    let fixture = native_source();
    let conn = &fixture.connection;
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    let mut state = ExtractionState::new(&[capability]);
    let scan = CompleteAnalysisCandidateScan {
        source_object_id: "web-1".to_string(),
        capability_key: capability.key.to_string(),
        extractor_version: ANALYSIS_EXTRACTOR_VERSION.to_string(),
        source_size: 32,
        content_identity: "test:web-1".to_string(),
        artifact_count: 4,
        timeline_event_count: 2,
        output_digest: "a".repeat(64),
        warnings: vec!["deterministic parser warning".to_string()],
        diagnostic_counts: [0, 1, 0, 0, 0],
    };

    state.replay_complete(capability, &scan);
    let dto = state.into_dto(stored_count(conn), "2026-07-18T00:00:00Z".to_string());

    assert_eq!(dto.scanned_count, 1);
    assert_eq!(dto.checkpoint_hit_count, 1);
    assert_eq!(dto.timeline_event_count, 2);
    assert_eq!(dto.warnings, scan.warnings);
    assert_eq!(dto.sections.len(), 1);
    assert_eq!(dto.sections[0].scanned_count, 1);
    assert_eq!(dto.sections[0].artifact_count, 4);
    assert_eq!(dto.sections[0].timeline_event_count, 2);
}

#[test]
fn clean_checkpoint_replay_counts_the_scanned_candidate() {
    let fixture = native_source();
    let conn = &fixture.connection;
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    let mut state = ExtractionState::new(&[capability]);

    state.replay_clean(capability);
    let dto = state.into_dto(stored_count(conn), "2026-07-18T00:00:00Z".to_string());

    assert_eq!(dto.scanned_count, 1);
    assert_eq!(dto.checkpoint_hit_count, 1);
    assert_eq!(dto.sections[0].scanned_count, 1);
}

fn stored_plugin_result(family: &str) -> AnalysisExtractionRunDto {
    let source = native_source();
    let mut artifact = warning_artifact(&FileEntryId("plugin-input".into()));
    artifact.family = family.into();
    artifact.extractor_id = Some("plugin.example".into());
    let mut digest =
        crate::analysis_service::extraction::output_digest::OutputDigestAccumulator::default();
    digest.record_artifact(&artifact);
    persistence_source::repositories::ArtifactRepo::new(&source.connection)
        .insert_batch(&[artifact], "case-analysis", "source-linux")
        .unwrap();
    let capability =
        crate::analysis_service::capability::find_capability("PluginArtifacts").unwrap();
    let mut state = ExtractionState::new(&[capability]);
    state.record_persisted_plugin_outcome(
        capability,
        PersistedExtractionOutcome {
            artifact_count: 1,
            timeline_event_count: 0,
            warnings: Vec::new(),
            output_digest: digest.finish(),
            diagnostic_counts: Default::default(),
        },
        Vec::new(),
    );
    state.into_dto(
        stored_count(&source.connection),
        "2026-11-13T00:00:00Z".into(),
    )
}

#[test]
fn plugin_family_outside_builtin_catalog_is_counted_in_run_total() {
    let result = stored_plugin_result("WeChatMessage");
    assert_eq!(result.artifact_count, 1);
    assert_eq!(result.sections.len(), 1);
    assert_eq!(result.sections[0].artifact_count, 1);
}

#[test]
fn plugin_record_in_builtin_family_is_counted_once() {
    let result = stored_plugin_result("Prefetch");
    assert_eq!(result.artifact_count, 1);
    assert_eq!(result.sections.len(), 1);
    assert_eq!(result.sections[0].artifact_count, 1);
}

#[test]
fn failed_plugin_increments_retryable_count_without_creating_a_checkpoint() {
    let source = native_source();
    let capability = crate::analysis_service::capability::find_capability("PluginArtifacts")
        .expect("plugin capability");
    let mut state = ExtractionState::new(&[capability]);
    state.record_persisted_plugin_outcome(
        capability,
        PersistedExtractionOutcome {
            artifact_count: 0,
            timeline_event_count: 0,
            warnings: vec!["plugin input could not be decoded".into()],
            output_digest: crate::analysis_service::extraction::output_digest::OutputDigestAccumulator::default().finish(),
            diagnostic_counts: Default::default(),
        },
        vec![PluginExtractFailure {
            plugin_id: "plugin.reader".into(),
            source_path: "data.db".into(),
            error: "input could not be decoded".into(),
        }],
    );
    assert_eq!(state.retryable_failure_count, 1);
    assert!(state.complete_scans.is_empty());
    assert!(state.clean_scans.is_empty());
    assert!(state.diagnostic_scans.is_empty());
    assert_eq!(state.take_plugin_failures().len(), 1);
    assert_eq!(
        state
            .into_dto(
                stored_count(&source.connection),
                "2026-11-13T00:00:00Z".into()
            )
            .status,
        AnalysisParseStatusDto::Partial
    );
}

fn stored_count(connection: &(impl SourceReadAccess + ?Sized)) -> u64 {
    ArtifactRepo::new(connection).count().unwrap()
}

#[test]
fn output_digest_is_canonical_across_insertion_order() {
    let source = FileEntryId("web-1".to_string());
    let mut first = warning_artifact(&source);
    first.title = "a".to_string();
    let mut second = warning_artifact(&source);
    second.title = "b".to_string();
    let forward = ExtractionOutcome {
        artifacts: vec![first.clone(), second.clone()],
        ..ExtractionOutcome::default()
    };
    let reverse = ExtractionOutcome {
        artifacts: vec![second, first],
        ..ExtractionOutcome::default()
    };

    assert_eq!(digest_outcome(&forward), digest_outcome(&reverse),);
}

#[test]
fn output_digest_preserves_duplicate_multiplicity() {
    let source = FileEntryId("web-1".to_string());
    let artifact = warning_artifact(&source);
    let single = ExtractionOutcome {
        artifacts: vec![artifact.clone()],
        ..ExtractionOutcome::default()
    };
    let duplicate = ExtractionOutcome {
        artifacts: vec![artifact.clone(), artifact],
        ..ExtractionOutcome::default()
    };

    assert_ne!(digest_outcome(&single), digest_outcome(&duplicate));
}

#[test]
fn retryable_source_read_failure_does_not_create_a_checkpoint() {
    let capability = crate::analysis_service::capability::find_capability("Registry")
        .expect("registry capability");
    let mut state = ExtractionState::new(&[capability]);

    state.record_retryable_failure(
        capability,
        "BitLocker volume is locked; register a verified unlock first".to_string(),
    );

    assert_eq!(state.retryable_failure_count, 1);
    assert!(state.clean_scans.is_empty());
    assert!(state.diagnostic_scans.is_empty());
    assert!(state.complete_scans.is_empty());
    assert!(state.clean_scans.is_empty());
    assert!(state.diagnostic_scans.is_empty());
    assert!(state.complete_scans.is_empty());
}

fn digest_outcome(outcome: &ExtractionOutcome) -> String {
    let mut digest =
        crate::analysis_service::extraction::output_digest::OutputDigestAccumulator::default();
    for artifact in &outcome.artifacts {
        digest.record_artifact(artifact);
    }
    for event in &outcome.timeline_events {
        digest.record_timeline_event(event);
    }
    digest.finish()
}

#[test]
fn registry_parser_upgrade_expires_only_registry_checkpoints() {
    let fixture = native_source();
    let conn = &fixture.connection;
    let registry = find_capability("Registry").unwrap();
    let browser = find_capability("BrowserHistory").unwrap();
    let mut clean = Vec::new();
    let mut diagnostics = Vec::new();
    for (id, capability, version) in [
        ("old-registry", registry, "1.3.5"),
        ("new-registry", registry, registry.extractor_version()),
        ("browser", browser, browser.extractor_version()),
    ] {
        clean.push(CleanAnalysisCandidateScan {
            source_object_id: format!("clean-{id}"),
            capability_key: capability.key.into(),
            extractor_version: version.into(),
            source_size: 8192,
            content_identity: id.into(),
        });
        diagnostics.push(DiagnosticAnalysisCandidateScan {
            source_object_id: format!("diagnostic-{id}"),
            capability_key: capability.key.into(),
            extractor_version: version.into(),
            source_size: 8192,
            content_identity: id.into(),
            warnings: vec!["format diagnostic".into()],
            diagnostic_counts: [0, 1, 0, 0, 0],
        });
    }
    AnalysisScanRepo::new(conn)
        .insert_checkpoint_batch(&clean, &diagnostics)
        .unwrap();
    let clean_keys = existing_clean_scan_keys(conn).unwrap();
    let diagnostic_keys = existing_diagnostic_scan_keys(conn).unwrap();
    assert_eq!(clean_keys.len(), 2);
    assert_eq!(diagnostic_keys.len(), 2);
    assert!(clean_keys.iter().any(|key| key.0 == "clean-new-registry"));
    assert!(clean_keys.iter().any(|key| key.0 == "clean-browser"));
    assert!(diagnostic_keys
        .keys()
        .any(|key| key.0 == "diagnostic-new-registry"));
    assert!(diagnostic_keys
        .keys()
        .any(|key| key.0 == "diagnostic-browser"));
}
