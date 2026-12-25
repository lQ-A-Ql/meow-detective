use super::*;
#[path = "runner/browser_wal.rs"]
mod browser_wal;
#[path = "runner/platform_orchestration.rs"]
mod platform_orchestration;
#[path = "runner/registry_page_log.rs"]
mod registry_page_log;
#[path = "runner/systemd_source.rs"]
mod systemd_source;
use crate::analysis_service::capability::LINUX_UMBRELLA_KEY;
use crate::analysis_service::extraction::candidate_processing::read_candidate_bytes_with_progress;
use crate::analysis_service::extraction::state::{
    AnalysisOutputProducer, AnalysisOutputReplacement,
};
use crate::analysis_service::extraction::ExtractionOutcome;
use crate::analysis_service::tests::runner_support::{
    run_analysis_extraction, run_analysis_extraction_with_cancel,
    run_analysis_extraction_with_plugin_loader, run_analysis_extraction_with_reader_limits,
    run_analysis_extraction_with_source, ExtractionTestInput,
};
use chrono::Utc;
use domain::{
    Artifact, ArtifactId, CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
    EntryType, FileEntry, FileEntryId, TimelineEvent, TimelineEventId,
};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_source::{SourceReadAccess, SourceWriteAccess, SourceWriteSession};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

#[test]
fn owned_candidate_bytes_are_reused_without_a_second_content_copy() {
    let candidate = EvidenceCandidate {
        file_id: FileEntryId("owned-bytes".to_string()),
        data_source_id: "source-linux".to_string(),
        partition_index: None,
        path: "var/www/html/index.php".to_string(),
        size: 4,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "test:owned-bytes".to_string(),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "File".to_string(),
        parser: "XFS".to_string(),
        category: LINUX_UMBRELLA_KEY.to_string(),
    };
    let input = vec![1, 2, 3, 4];
    let input_ptr = input.as_ptr();
    let mut input = Some(input);

    let bytes = read_candidate_bytes_with_progress(
        &candidate,
        4,
        &AtomicBool::new(false),
        &mut |_, _| {
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(
                input.take().expect("candidate bytes requested once"),
            ))
        },
        |_| {},
    )
    .expect("read owned candidate bytes");

    assert_eq!(bytes, vec![1, 2, 3, 4]);
    assert_eq!(bytes.as_ptr(), input_ptr);
}

#[test]
fn systemd_preparation_collects_dracut_symlink_targets_outside_systemd_directories() {
    let mut connection = source_connection();
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("etc")).unwrap();
    let mut directory = file_entry("etc-directory", "etc", 0, false);
    directory.entry_type = EntryType::Directory;
    insert_file(&connection.connection, directory);
    let inputs = [
        ("escaped-unit", r"usr/lib/systemd/system/run-vmblock\x2dfuse.mount",
            "[Unit]\nDescription=Escaped unit name\n[Mount]\nWhat=vmblock\nWhere=/run/vmblock-fuse\n", 0o100644),
        ("unit", "usr/lib/systemd/system/dracut-cmdline.service",
            "../../dracut/modules.d/98systemd/dracut-cmdline.service", 0o120777),
        ("target", "usr/lib/dracut/modules.d/98systemd/dracut-cmdline.service",
            "[Unit]\nDescription=Dracut command line\n[Service]\nType=oneshot\nExecStart=/usr/bin/true\n", 0o100644),
    ];
    let mut paths = BTreeMap::new();
    for (id, path, bytes, mode) in inputs {
        let physical = root.path().join(id);
        std::fs::write(&physical, bytes).unwrap();
        let mut entry = file_entry(id, path, bytes.len() as u64, false);
        entry.unix_mode = Some(mode);
        insert_file(&connection.connection, entry);
        paths.insert(id.to_owned(), physical);
    }
    let mut progress = |_| {};
    let result = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Linux,
        &["LinuxSystemConfig"],
        &AtomicBool::new(false),
        &mut progress,
        |candidate, _| {
            std::fs::File::open(&paths[&candidate.file_id.0])
                .map(|file| CandidateSource::Reader(Box::new(file)))
                .map_err(Into::into)
        },
    )
    .unwrap();
    assert_eq!(result.retryable_failure_count, 0);
    assert!(result
        .dto
        .warnings
        .iter()
        .all(|warning| !warning.contains("dangling")));
    assert!(native_files(&connection.connection)
        .iter()
        .any(|artifact| { artifact.title.contains("dracut-cmdline.service") }));
}

#[test]
fn systemd_markers_require_current_source_identity() {
    let preload = crate::analysis_service::extraction::systemd_preload::SystemdPreload::default();
    let mut missing_table = persistence_source::test_fixtures::bare_source_session().unwrap();
    assert!(preload.persist_markers(&mut missing_table).is_err());
    let mut source = source_connection();
    preload.persist_markers(&mut source.connection).unwrap();
    persistence_source::test_fixtures::remove_source_identity(&source.connection).unwrap();
    assert!(matches!(
        preload.persist_markers(&mut source.connection),
        Err(AnalysisServiceError::InvalidInput(_))
    ));
}

#[test]
fn candidate_reader_reports_monotonic_byte_progress() {
    let candidate = EvidenceCandidate {
        file_id: FileEntryId("streamed-bytes".to_string()),
        data_source_id: "source-linux".to_string(),
        partition_index: None,
        path: "var/log/messages".to_string(),
        size: 192 * 1024,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "test:streamed-bytes".to_string(),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "File".to_string(),
        parser: "XFS".to_string(),
        category: LINUX_UMBRELLA_KEY.to_string(),
    };
    let expected = vec![0x5a; candidate.size as usize];
    let mut expected = Some(expected);
    let mut byte_progress = Vec::new();

    let bytes = read_candidate_bytes_with_progress(
        &candidate,
        candidate.size as usize,
        &AtomicBool::new(false),
        &mut |_, _| {
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Reader(Box::new(
                std::io::Cursor::new(expected.take().expect("candidate requested once")),
            )))
        },
        |bytes_read| byte_progress.push(bytes_read),
    )
    .expect("read streamed candidate bytes");

    assert_eq!(bytes.len(), candidate.size as usize);
    assert_eq!(byte_progress.last().copied(), Some(candidate.size as usize));
    assert!(byte_progress.windows(2).all(|pair| pair[0] < pair[1]));
}

fn output_candidate() -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: FileEntryId("web-output".to_string()),
        data_source_id: "source-linux".to_string(),
        partition_index: None,
        path: "var/www/html/index.php".to_string(),
        size: 128,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "test:web-output".to_string(),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "File".to_string(),
        parser: "XFS".to_string(),
        category: LINUX_UMBRELLA_KEY.to_string(),
    }
}

fn persist_outcome_for_test(
    connection: &mut SourceWriteSession,
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
    outcome: ExtractionOutcome,
) -> Result<(), AnalysisServiceError> {
    crate::analysis_service::tests::reseal_source_generation(connection);
    let source_id =
        crate::analysis_service::extraction::output_persistence::resolve_output_data_source_id(
            connection,
        )?;
    let replacements = [AnalysisOutputReplacement {
        source_object_id: candidate.file_id.0.clone(),
        producer: AnalysisOutputProducer::Prefix(capability.producer_prefix()),
    }];
    let output = crate::analysis_service::extraction::native_output::begin_streaming(
        connection,
        &source_id,
        &AtomicBool::new(false),
        |_| {},
    )?;
    let observation = output.persist_outcome(outcome)?;
    output.complete_replacements(&replacements, &AtomicBool::new(false))?;
    let mut state = ExtractionState::new(&[capability]);
    state.record_persisted_outcome(capability, candidate, observation);
    output.rebuild_derived_metrics(&AtomicBool::new(false), |_| {})?;
    let staged = output.seal(&AtomicBool::new(false), |_, _| {})?;
    crate::analysis_service::extraction::output_persistence::commit_analysis_control(
        connection, &mut state, staged,
    )?;
    Ok(())
}

fn persist_plugin_outcome_for_test(
    connection: &mut SourceWriteSession,
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
    outcome: ExtractionOutcome,
    producer_ids: &[String],
) -> Result<(), AnalysisServiceError> {
    crate::analysis_service::tests::reseal_source_generation(connection);
    let source_id =
        crate::analysis_service::extraction::output_persistence::resolve_output_data_source_id(
            connection,
        )?;
    let replacements = producer_ids
        .iter()
        .map(|producer| AnalysisOutputReplacement {
            source_object_id: candidate.file_id.0.clone(),
            producer: AnalysisOutputProducer::ExtractorId(producer.clone()),
        })
        .collect::<Vec<_>>();
    let output = crate::analysis_service::extraction::native_output::begin_streaming(
        connection,
        &source_id,
        &AtomicBool::new(false),
        |_| {},
    )?;
    let observation = output.persist_outcome(outcome)?;
    output.complete_replacements(&replacements, &AtomicBool::new(false))?;
    let mut state = ExtractionState::new(&[capability]);
    state.record_persisted_plugin_outcome(capability, observation, Vec::new());
    output.rebuild_derived_metrics(&AtomicBool::new(false), |_| {})?;
    let staged = output.seal(&AtomicBool::new(false), |_, _| {})?;
    crate::analysis_service::extraction::output_persistence::commit_analysis_control(
        connection, &mut state, staged,
    )?;
    Ok(())
}

fn artifact(id: &str, source_id: &str, extractor_id: &str, version: &str) -> Artifact {
    Artifact {
        id: ArtifactId(id.to_string()),
        family: "LinuxWebFinding".to_string(),
        title: id.to_string(),
        summary: "summary".to_string(),
        source_object_id: Some(FileEntryId(source_id.to_string())),
        extractor_id: Some(extractor_id.to_string()),
        extractor_version: Some(version.to_string()),
        confidence: Some(0.85),
        source_attribution: None,
        created_at: Utc::now(),
        attrs: BTreeMap::from([(
            "dataSourceId".to_string(),
            serde_json::Value::String("source-linux".to_string()),
        )]),
    }
}

fn event(id: &str, source_id: &str, parser_id: &str, version: &str) -> TimelineEvent {
    TimelineEvent {
        id: TimelineEventId(id.to_string()),
        source_object_id: source_id.to_string(),
        event_type: "REGISTRY_HIVE_LAST_WRITE".to_string(),
        timestamp: Utc::now(),
        title: id.to_string(),
        description: "description".to_string(),
        parser_id: Some(parser_id.to_string()),
        parser_version: Some(version.to_string()),
        confidence: Some(0.85),
        source_attribution: None,
        attrs: BTreeMap::new(),
    }
}

struct SourceFixture {
    _root: tempfile::TempDir,
    connection: SourceWriteSession,
}

fn source_connection() -> SourceFixture {
    let root = tempfile::tempdir().expect("create source fixture");
    let source_dir = root.path().join("case/sources/source-linux");
    std::fs::create_dir_all(&source_dir).expect("create source directory");
    let db_path = source_dir.join("source.db");
    let connection =
        SourceWriteSession::open_at_path(&db_path, "source-linux").expect("open source database");
    persistence_source::repositories::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(
            &CaseId("case-1".into()),
            &DataSource {
                id: DataSourceId("source-linux".into()),
                name: "Linux source".into(),
                kind: DataSourceKind::Raw,
                source_path: "test.raw".into(),
                imported_at: chrono::DateTime::parse_from_rfc3339("2026-07-18T00:00:00Z")
                    .expect("parse source import timestamp")
                    .with_timezone(&Utc),
                provenance: DataSourceProvenance::unknown(),
            },
        )
        .expect("register source database owner");
    persistence_source::runtime::ReadWriteStorageRuntime::open(source_dir.join("source.fjall"))
        .expect("open source runtime");
    SourceFixture {
        _root: root,
        connection,
    }
}

fn native_files(connection: &(impl SourceReadAccess + ?Sized)) -> Vec<Artifact> {
    ArtifactRepo::new(connection)
        .list_by_family(None)
        .expect("list native artifacts")
}

fn native_events(connection: &(impl SourceReadAccess + ?Sized)) -> Vec<TimelineEvent> {
    TimelineRepo::new(connection)
        .query_filtered(0, 10_000, None, None, None)
        .expect("list native timeline")
}

fn native_artifact_ids(connection: &(impl SourceReadAccess + ?Sized)) -> Vec<String> {
    let mut ids = native_files(connection)
        .into_iter()
        .map(|artifact| artifact.id.0)
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

fn native_event_ids(connection: &(impl SourceReadAccess + ?Sized)) -> Vec<String> {
    let mut ids = native_events(connection)
        .into_iter()
        .map(|event| event.id.0)
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

fn native_event_exists(connection: &(impl SourceReadAccess + ?Sized), id: &str) -> bool {
    TimelineRepo::new(connection)
        .find_by_id(id)
        .expect("read native event")
        .is_some()
}

fn native_artifact_exists(connection: &(impl SourceReadAccess + ?Sized), id: &str) -> bool {
    ArtifactRepo::new(connection)
        .find_by_id(id)
        .expect("read native artifact")
        .is_some()
}

fn tamper_native_artifact(connection: &(impl SourceWriteAccess + ?Sized), artifact_id: &str) {
    let mut artifact = native_files(connection)
        .into_iter()
        .find(|artifact| artifact.id.0 == artifact_id)
        .expect("find native artifact");
    artifact.summary = "tampered".to_string();
    ArtifactRepo::new(connection)
        .insert_batch(&[artifact], "case-1", "source-linux")
        .expect("tamper native artifact");
}

fn inject_corrupt_timeline(connection: &(impl SourceWriteAccess + ?Sized)) {
    let mut corrupt = native_events(connection)
        .into_iter()
        .next()
        .expect("fixture has an existing event");
    corrupt.id = TimelineEventId("corrupt-event".into());
    TimelineRepo::new(connection)
        .insert_batch_with_case(&[corrupt], "case-1")
        .expect("insert indexed event in the replacement scope");
    let store = persistence_source::runtime::open_store_for_write(connection)
        .expect("open source store")
        .expect("configured source store");
    let record_key = persistence_source::test_fixtures::encode_key(
        "timeline.record",
        &[
            persistence_source::test_fixtures::KeyPart::Text("source-linux".to_string()),
            persistence_source::test_fixtures::KeyPart::Text("corrupt-event".to_string()),
        ],
    )
    .expect("encode corrupt event key");
    store
        .write_raw(
            persistence_source::test_fixtures::KeyspaceName::TimelineRecords,
            record_key,
            b"corrupt".to_vec(),
            persistence_source::store::PersistMode::SyncAll,
        )
        .expect("inject corrupt timeline record");
}

fn insert_file(connection: &(impl SourceWriteAccess + ?Sized), file: FileEntry) {
    FileRepo::new(connection)
        .insert_batch(&[file])
        .expect("insert native file catalog entry");
}

fn publish_catalog_change(connection: &(impl SourceWriteAccess + ?Sized), file: FileEntry) {
    use persistence_source::store::ArtifactRecordStore;
    use persistence_source::store::CatalogRecordStore;
    use persistence_source::store::PersistMode;
    use persistence_source::store::ScanDirection;
    use persistence_source::store::SourceStore;
    use persistence_source::store::TimelineRecordStore;
    use persistence_source::test_fixtures::DatabaseConfig;
    let current = persistence_source::runtime::open_store_for_write(connection)
        .unwrap()
        .expect("configured source store");
    let catalog = CatalogRecordStore::from_source_store((*current).clone());
    let page = catalog
        .list_all(
            &catalog.read_snapshot(),
            "source-linux",
            None,
            ScanDirection::Forward,
            8191,
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    let mut records = page.records;
    records.retain(|record| record.id != file.id.0);
    records.push(persistence_source::repositories::file_record(&file));
    let artifacts = native_files(connection)
        .iter()
        .map(|artifact| persistence_source::repositories::artifact_record(artifact, "source-linux"))
        .collect::<Vec<_>>();
    let events = native_events(connection)
        .iter()
        .map(|event| persistence_source::repositories::timeline_record(event, "source-linux"))
        .collect::<Vec<_>>();
    let original = persistence_source::control::generation_name(connection).unwrap();
    let name = format!("source.fjall.build.catalog-{}", uuid::Uuid::new_v4());
    let path = current.database().path().parent().unwrap().join(&name);
    let next = SourceStore::open(path, DatabaseConfig::default()).unwrap();
    CatalogRecordStore::from_source_store(next.clone())
        .upsert_batch(&records, PersistMode::Buffer)
        .unwrap();
    ArtifactRecordStore::from_source_store(next.clone())
        .upsert_batch(&artifacts, PersistMode::Buffer)
        .unwrap();
    TimelineRecordStore::from_source_store(next.clone())
        .upsert_batch(&events, PersistMode::Buffer)
        .unwrap();
    next.database().persist(PersistMode::SyncAll).unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &next,
        "source-linux",
        &name,
        &"a".repeat(64),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    drop(next);
    persistence_source::control::bind_generation_if_current(connection, &original, &name).unwrap();
}

fn insert_partitioned_file(
    connection: &(impl SourceWriteAccess + ?Sized),
    file: FileEntry,
    partition: usize,
) {
    persistence_source::repositories::upsert_files_with_partition(connection, &[file], partition)
        .expect("insert partitioned native file catalog entry");
}

fn file_entry(id: &str, path: &str, size: u64, encrypted: bool) -> FileEntry {
    FileEntry {
        id: FileEntryId(id.to_string()),
        parent_id: None,
        data_source_id: DataSourceId("source-linux".to_string()),
        path: path.to_string(),
        name: path.rsplit('/').next().unwrap_or(path).to_string(),
        entry_type: EntryType::File,
        size: Some(size),
        ext: path.rsplit_once('.').map(|(_, ext)| ext.to_string()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}

#[test]
#[cfg(windows)]
fn unreadable_changed_candidate_preserves_last_published_records() {
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;

    let mut connection = source_connection();
    let path = connection._root.path().join("inbox.mbox");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/email/simple.mbox");
    std::fs::copy(fixture, &path).expect("copy the public mbox fixture");
    let mut file = file_entry(
        "mail",
        "mail/inbox.mbox",
        path.metadata().unwrap().len(),
        false,
    );
    insert_file(&connection.connection, file.clone());
    let first = run_analysis_extraction(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["Email"],
        |_| File::open(&path).map(|file| Box::new(file) as Box<dyn Read>),
    )
    .expect("extract the readable mbox");
    assert!(first.artifact_count > 0);
    let before = native_artifact_ids(&connection.connection);

    let modified = std::time::SystemTime::now();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    file.modified_at = Some(modified.into());
    publish_catalog_change(&connection.connection, file);
    let _exclusive = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let second = run_analysis_extraction(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["Email"],
        |_| File::open(&path).map(|file| Box::new(file) as Box<dyn Read>),
    )
    .expect("report the read failure without removing the prior result");
    assert!(!second.warnings.is_empty());
    assert_eq!(native_artifact_ids(&connection.connection), before);
}

#[test]
fn plugin_only_preparation_uses_partition_timezones_without_systemd_parsing() {
    use std::fs::File;
    let connection = source_connection();
    let inputs = [
        (
            "zone-one",
            "[P1]/etc/timezone",
            1,
            b"Asia/Shanghai\n".as_slice(),
        ),
        ("zone-two", "[P2]/etc/timezone", 2, b"UTC\n".as_slice()),
        (
            "unit",
            "[P1]/etc/systemd/system/demo.service",
            1,
            b"[Service]\nExecStart=/usr/bin/demo\n".as_slice(),
        ),
    ];
    let mut paths = std::collections::HashMap::new();
    for (id, path, partition, bytes) in inputs {
        let input_path = connection._root.path().join(id);
        std::fs::write(&input_path, bytes).unwrap();
        paths.insert(id.to_string(), input_path);
        insert_partitioned_file(
            &connection.connection,
            file_entry(id, path, bytes.len() as u64, false),
            partition,
        );
    }
    let catalog = PreparationCatalog::load_from_source(
        &connection.connection,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(catalog.scanned_records(), 3);
    let selected = analyzer_for(DataSourcePlatform::Linux)
        .unwrap()
        .select_capabilities(&["PluginArtifacts"])
        .unwrap();
    let candidate = EvidenceCandidate {
        file_id: FileEntryId("unit".into()),
        data_source_id: "source-linux".into(),
        partition_index: Some(1),
        path: "[P1]/etc/systemd/system/demo.service".into(),
        size: paths["unit"].metadata().unwrap().len(),
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "unit-input".into(),
        companions: Vec::new(),
        evidence_kind: "plugin".into(),
        parser: "plugin.unit".into(),
        category: "PluginArtifacts".into(),
        modified_at: None,
    };
    let mut updates = |_| {};
    let mut progress =
        ExtractionProgressReporter::new(DataSourcePlatform::Linux, &selected, &mut updates);
    let scans = load_checkpoint_scans(&connection.connection, &mut progress, None).unwrap();
    let checkpoints = scans.existing();
    let mut reads = Vec::new();
    let mut reader = |candidate: &EvidenceCandidate, _| {
        reads.push(candidate.file_id.0.clone());
        File::open(&paths[&candidate.file_id.0])
            .map(|file| CandidateSource::Reader(Box::new(file)))
            .map_err(Into::into)
    };
    let preloads = prepare_run_preloads(
        DataSourcePlatform::Linux,
        std::slice::from_ref(&candidate),
        &selected,
        &checkpoints,
        &catalog,
        &mut progress,
        &AtomicBool::new(false),
        None,
        &mut reader,
        None,
    )
    .unwrap();
    assert!(preloads.systemd.identities.is_empty());
    assert!(reads.iter().all(|id| id == "zone-one" || id == "zone-two"));
    assert_eq!(
        preloads.linux_log_time.for_candidate(&candidate).tz_label(),
        "Asia/Shanghai"
    );
    let mut second_partition = candidate;
    second_partition.partition_index = Some(2);
    assert_eq!(
        preloads
            .linux_log_time
            .for_candidate(&second_partition)
            .tz_label(),
        "UTC"
    );
}

#[test]
fn empty_plugin_run_preserves_native_linux_catalog_metadata() {
    use persistence_source::repositories::SourceMetaRepo;
    let mut connection = source_connection();
    let previous = LinuxCatalogMetadata {
        kernel_image_versions: vec!["6.1.0".into()],
        ..Default::default()
    };
    let previous = serde_json::to_string(&previous).unwrap();
    let key = crate::analysis_service::candidates::LINUX_CATALOG_METADATA_KEY;
    SourceMetaRepo::new(&connection.connection)
        .write(key, &previous)
        .unwrap();
    let mut updates = |_| {};
    let mut reads = 0;
    let path = connection._root.path().join("input");
    std::fs::write(&path, b"input").unwrap();
    run_analysis_extraction_with_plugin_loader(
        ExtractionTestInput {
            connection: &mut connection.connection,
            case_id: "case-1",
            platform: DataSourcePlatform::Linux,
            categories: &["PluginArtifacts"],
        },
        &AtomicBool::new(false),
        &mut updates,
        |_, _| {
            reads += 1;
            std::fs::File::open(&path)
                .map(|file| CandidateSource::Reader(Box::new(file)))
                .map_err(Into::into)
        },
        &PluginLoadReport::default,
    )
    .unwrap();
    assert_eq!(reads, 0);
    assert_eq!(
        SourceMetaRepo::new(&connection.connection)
            .read(key)
            .unwrap()
            .as_deref(),
        Some(previous.as_str())
    );
}

#[test]
fn output_replacement_commits_artifacts_timeline_and_checkpoint_atomically() {
    let mut connection = source_connection();
    let candidate = output_candidate();
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[artifact(
                "old-artifact",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
            &candidate.data_source_id,
        )
        .expect("insert old artifact");
    TimelineRepo::new(&connection.connection)
        .insert_batch_with_case(
            &[event(
                "old-event",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
        )
        .expect("insert old event");
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    persist_outcome_for_test(
        &mut connection.connection,
        &candidate,
        capability,
        ExtractionOutcome {
            artifacts: vec![artifact(
                "new-artifact",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            timeline_events: vec![event(
                "new-event",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            warnings: Vec::new(),
            diagnostic_counts: Default::default(),
        },
    )
    .expect("replace analysis outputs");

    assert_eq!(
        ArtifactRepo::new(&connection.connection)
            .count()
            .expect("count artifacts"),
        1
    );
    assert_eq!(
        TimelineRepo::new(&connection.connection)
            .count()
            .expect("count timeline"),
        1
    );
    assert_eq!(
        persistence_source::test_fixtures::count_complete_analysis_checkpoints(
            &connection.connection
        )
        .expect("count complete checkpoints"),
        1
    );
}

#[test]
fn output_replacement_rolls_back_when_timeline_insert_fails() {
    let mut connection = source_connection();
    let candidate = output_candidate();
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[artifact(
                "old-artifact",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
            &candidate.data_source_id,
        )
        .expect("insert old artifact");
    TimelineRepo::new(&connection.connection)
        .insert_batch_with_case(
            &[event(
                "old-event",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
        )
        .expect("insert old event");
    inject_corrupt_timeline(&connection.connection);
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    persist_outcome_for_test(
        &mut connection.connection,
        &candidate,
        capability,
        ExtractionOutcome {
            artifacts: vec![artifact(
                "new-artifact",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            timeline_events: vec![event(
                "new-event",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            warnings: Vec::new(),
            diagnostic_counts: Default::default(),
        },
    )
    .expect_err("timeline failure must roll back the replacement");

    assert_eq!(
        native_artifact_ids(&connection.connection),
        vec!["old-artifact".to_string()]
    );
    assert!(native_event_exists(&connection.connection, "old-event"));
    assert_eq!(
        persistence_source::test_fixtures::count_complete_analysis_checkpoints(
            &connection.connection
        )
        .expect("count complete checkpoints"),
        0
    );
}

#[test]
fn output_replacement_rolls_back_when_artifact_source_attribution_conflicts() {
    let mut connection = source_connection();
    let candidate = output_candidate();
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[artifact(
                "old-artifact",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
            &candidate.data_source_id,
        )
        .expect("insert old artifact");
    TimelineRepo::new(&connection.connection)
        .insert_batch_with_case(
            &[event(
                "old-event",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
        )
        .expect("insert old event");
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    let mut conflicting_artifact = artifact(
        "new-artifact",
        &candidate.file_id.0,
        "linux.web.current",
        crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
    );
    conflicting_artifact.attrs.insert(
        "dataSourceId".to_string(),
        serde_json::Value::String("source-windows".to_string()),
    );
    let error = persist_outcome_for_test(
        &mut connection.connection,
        &candidate,
        capability,
        ExtractionOutcome {
            artifacts: vec![conflicting_artifact],
            timeline_events: vec![event(
                "new-event",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            warnings: Vec::new(),
            diagnostic_counts: Default::default(),
        },
    )
    .expect_err("source attribution conflict must roll back the replacement");

    assert!(error.to_string().contains("source-windows"));
    assert!(error.to_string().contains("source-linux"));
    assert_eq!(
        native_artifact_ids(&connection.connection),
        vec!["old-artifact".to_string()]
    );
    assert_eq!(
        native_event_ids(&connection.connection),
        vec!["old-event".to_string()]
    );
    assert_eq!(
        persistence_source::test_fixtures::count_complete_analysis_checkpoints(
            &connection.connection
        )
        .expect("count complete checkpoints"),
        0
    );
}

#[test]
fn complete_checkpoint_is_ignored_after_persisted_output_tampering() {
    let mut connection = source_connection();
    let candidate = output_candidate();
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    persist_outcome_for_test(
        &mut connection.connection,
        &candidate,
        capability,
        ExtractionOutcome {
            artifacts: vec![artifact(
                "new-artifact",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            timeline_events: vec![event(
                "new-event",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            warnings: Vec::new(),
            diagnostic_counts: Default::default(),
        },
    )
    .expect("persist analysis outputs");

    let key = (
        candidate.file_id.0.clone(),
        capability.key.to_string(),
        candidate.size,
        candidate.content_identity.clone(),
    );
    assert!(existing_complete_scan_keys(&connection.connection)
        .expect("validate complete checkpoint")
        .contains_key(&key));

    tamper_native_artifact(&connection.connection, "new-artifact");

    assert!(!existing_complete_scan_keys(&connection.connection)
        .expect("revalidate complete checkpoint")
        .contains_key(&key));
}

#[test]
fn complete_checkpoint_is_ignored_when_stale_producer_output_remains() {
    let mut connection = source_connection();
    let candidate = output_candidate();
    let capability = crate::analysis_service::capability::find_capability("LinuxWebServices")
        .expect("web capability");
    persist_outcome_for_test(
        &mut connection.connection,
        &candidate,
        capability,
        ExtractionOutcome {
            artifacts: vec![artifact(
                "current-artifact",
                &candidate.file_id.0,
                "linux.web.current",
                crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION,
            )],
            warnings: Vec::new(),
            timeline_events: Vec::new(),
            diagnostic_counts: Default::default(),
        },
    )
    .expect("persist current output");
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[artifact(
                "stale-artifact",
                &candidate.file_id.0,
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
            &candidate.data_source_id,
        )
        .expect("insert stale output");

    let key = (
        candidate.file_id.0.clone(),
        capability.key.to_string(),
        candidate.size,
        candidate.content_identity.clone(),
    );
    assert!(!existing_complete_scan_keys(&connection.connection)
        .expect("validate complete checkpoint")
        .contains_key(&key));
}

#[test]
fn internal_execution_persists_retryable_read_diagnostics() {
    let mut connection = source_connection();
    insert_file(
        &connection.connection,
        file_entry("read-failure", "var/www/html/index.php", 128, false),
    );
    let cancel = AtomicBool::new(false);
    let mut updates = Vec::new();
    let mut collect_progress = |update: super::ExtractionProgressUpdate| updates.push(update);

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Linux,
        &["LinuxWebServices"],
        &cancel,
        &mut collect_progress,
        |_, _| {
            std::fs::File::open(connection._root.path().join("missing-evidence"))
                .map(|file| CandidateSource::Reader(Box::new(file)))
                .map_err(Into::into)
        },
    )
    .expect("return retryable extraction result");

    assert_eq!(execution.retryable_failure_count, 1);
    assert_eq!(
        execution.dto.status,
        domain::analysis_query::AnalysisParseStatusDto::Failed
    );
    assert!(updates.iter().any(|update| {
        update.phase == domain::analysis_query::AnalysisExtractionPhaseDto::Failed
    }));
    assert!(updates.iter().all(|update| {
        update.phase != domain::analysis_query::AnalysisExtractionPhaseDto::Completed
    }));
    assert_eq!(
        persistence_source::test_fixtures::count_analysis_checkpoints(&connection.connection)
            .expect("count checkpoints"),
        1
    );
}

fn insert_rbd_web_candidate(connection: &(impl SourceWriteAccess + ?Sized), encrypted: bool) {
    persistence_source::test_fixtures::set_source_kind(
        connection,
        &DataSourceId("source-linux".into()),
        DataSourceKind::CephRbd,
    )
    .expect("mark source as derived RBD");
    let entry = file_entry("rbd-web", "var/www/html/index.php", 128, encrypted);
    insert_partitioned_file(connection, entry, 2);
}

#[test]
fn encrypted_rbd_candidate_never_opens_provider_and_removes_stale_outputs() {
    let mut connection = source_connection();
    insert_rbd_web_candidate(&connection.connection, true);
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[artifact(
                "stale-artifact",
                "rbd-web",
                "linux.web.old",
                "0.9.0",
            )],
            "case-1",
            "source-linux",
        )
        .expect("insert stale artifact from the pre-fix analysis path");
    TimelineRepo::new(&connection.connection)
        .insert_batch_with_case(
            &[event("stale-event", "rbd-web", "linux.web.old", "0.9.0")],
            "case-1",
        )
        .expect("insert stale timeline output from the pre-fix analysis path");
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};
    let mut provider_calls = 0usize;

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Linux,
        &["LinuxWebServices"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            provider_calls += 1;
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(b"ciphertext".to_vec()))
        },
    )
    .expect("return explicit unsupported extraction result");

    assert_eq!(
        provider_calls, 0,
        "encrypted evidence must not reach the RBD provider"
    );
    assert_eq!(execution.dto.artifact_count, 0);
    assert_eq!(execution.dto.timeline_event_count, 0);
    assert!(execution.dto.warnings.iter().any(|warning| {
        warning.contains("EFS-encrypted")
            && warning.contains("unsupported for analysis")
            && warning.contains("content was not read")
    }));
    assert!(execution
        .dto
        .warnings
        .iter()
        .all(|warning| !warning.contains("var/www/html/index.php")));
    assert_eq!(
        ArtifactRepo::new(&connection.connection).count().unwrap(),
        0
    );
    assert_eq!(
        TimelineRepo::new(&connection.connection).count().unwrap(),
        0
    );
}

#[test]
fn unencrypted_rbd_candidate_still_reads_through_provider() {
    let mut connection = source_connection();
    insert_rbd_web_candidate(&connection.connection, false);
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};
    let mut provider_calls = 0usize;

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Linux,
        &["LinuxWebServices"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            provider_calls += 1;
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(
                b"<?php echo 'ok'; ?>".to_vec(),
            ))
        },
    )
    .expect("extract ordinary RBD candidate");

    assert_eq!(provider_calls, 1);
    assert!(!execution
        .dto
        .warnings
        .iter()
        .any(|warning| warning.contains("EFS-encrypted")));
}

#[test]
fn encrypted_rbd_event_log_never_opens_seekable_provider() {
    let mut connection = source_connection();
    persistence_source::test_fixtures::set_source_kind(
        &connection.connection,
        &DataSourceId("source-linux".into()),
        DataSourceKind::CephRbd,
    )
    .expect("mark source as derived RBD");
    let entry = file_entry(
        "rbd-evtx",
        "Windows/System32/winevt/Logs/Security.evtx",
        4096,
        true,
    );
    insert_partitioned_file(&connection.connection, entry, 2);
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};
    let mut provider_calls = 0usize;

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            provider_calls += 1;
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(vec![0u8; 4096]),
            )))
        },
    )
    .expect("return explicit unsupported EVTX extraction result");

    assert_eq!(provider_calls, 0);
    assert_eq!(execution.dto.artifact_count, 0);
    assert_eq!(execution.dto.timeline_event_count, 0);
    assert!(execution
        .dto
        .warnings
        .iter()
        .any(|warning| warning.contains("EFS-encrypted")));
}

#[test]
fn nonseekable_evtx_reuses_staged_visitor_and_matches_seekable_output() {
    let bytes = std::fs::read(testing::fixtures::tiny_system_evtx()).unwrap();
    let parse = |seekable| {
        let mut fixture = source_connection();
        insert_event_log_candidate(&fixture.connection, bytes.len() as u64);
        let execution = run_analysis_extraction_with_source(
            &mut fixture.connection,
            "case-1",
            DataSourcePlatform::Windows,
            &["EventLogs"],
            &AtomicBool::new(false),
            &mut |_| {},
            |_, _| {
                let buffer = std::io::Cursor::new(bytes.clone());
                Ok::<_, FileServiceError>(if seekable {
                    CandidateSource::Seekable(Box::new(buffer))
                } else {
                    CandidateSource::Reader(Box::new(buffer))
                })
            },
        )
        .unwrap();
        (
            execution.dto.artifact_count,
            execution.dto.timeline_event_count,
        )
    };
    let expected = parse(true);
    assert!(expected.0 > 0);
    assert_eq!(parse(false), expected);
}

#[test]
fn seekable_evtx_persists_atomically_and_replays_complete_checkpoint() {
    let mut connection = source_connection();
    let bytes = std::fs::read(testing::fixtures::tiny_system_evtx())
        .expect("read public System.evtx fixture");
    insert_event_log_candidate(&connection.connection, bytes.len() as u64);
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};

    let first = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(bytes.clone()),
            )))
        },
    )
    .expect("stream and persist EVTX outputs");

    assert_eq!(first.dto.scanned_count, 1);
    assert!(first.dto.artifact_count > 0);
    assert_eq!(first.dto.timeline_event_count, 0);
    let mut provider_calls = 0usize;
    let second = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            provider_calls += 1;
            panic!("checkpoint replay must not read evidence")
        },
    )
    .expect("replay complete EVTX checkpoint");

    assert_eq!(provider_calls, 0);
    assert_eq!(second.dto.checkpoint_hit_count, 1);
    assert_eq!(second.dto.artifact_count, first.dto.artifact_count);
    assert_eq!(
        second.dto.timeline_event_count,
        first.dto.timeline_event_count
    );
}

#[test]
fn seekable_evtx_insert_failure_rolls_back_output_replacement() {
    let mut connection = source_connection();
    let bytes = std::fs::read(testing::fixtures::tiny_system_evtx())
        .expect("read public System.evtx fixture");
    insert_event_log_candidate(&connection.connection, bytes.len() as u64);
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[artifact(
                "old-evtx-artifact",
                "system-evtx",
                "evtx.structured.old",
                "0.9.0",
            )],
            "case-1",
            "source-linux",
        )
        .expect("insert previous EVTX artifact");
    TimelineRepo::new(&connection.connection)
        .insert_batch_with_case(
            &[event(
                "old-evtx-event",
                "system-evtx",
                "evtx.structured.old",
                "0.9.0",
            )],
            "case-1",
        )
        .expect("insert previous EVTX event");
    inject_corrupt_timeline(&connection.connection);
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};

    let result = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(bytes.clone()),
            )))
        },
    );
    assert!(
        result.is_err(),
        "injected batch failure must abort extraction"
    );

    assert!(native_artifact_exists(
        &connection.connection,
        "old-evtx-artifact"
    ));
    assert!(native_event_exists(
        &connection.connection,
        "old-evtx-event"
    ));
}

#[test]
fn corrupt_evtx_is_classified_and_replayed_without_retryable_read_failure() {
    let mut connection = source_connection();
    let bytes = vec![0u8; 4096];
    insert_event_log_candidate(&connection.connection, bytes.len() as u64);
    let cancel = AtomicBool::new(false);
    let mut progress = |_| {};
    let first = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut progress,
        |_, _| {
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(bytes.clone()),
            )))
        },
    )
    .unwrap();
    assert_eq!(first.retryable_failure_count, 0);
    assert_eq!(first.dto.diagnostic_counts.corrupt_inputs, 1);
    let second = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut progress,
        |_, _| -> CandidateReadResult {
            panic!("validated diagnostic checkpoint should be reused")
        },
    )
    .unwrap();
    assert_eq!(second.dto.diagnostic_counts, first.dto.diagnostic_counts);
    assert_eq!(second.dto.checkpoint_hit_count, 1);
}

#[test]
fn seekable_evtx_reparses_checkpoint_from_before_ntfs_valid_data_fix() {
    let mut connection = source_connection();
    let bytes = std::fs::read(testing::fixtures::tiny_system_evtx()).unwrap();
    insert_event_log_candidate(&connection.connection, bytes.len() as u64);
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};
    let first = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(bytes.clone()),
            )))
        },
    )
    .unwrap();
    let repository =
        persistence_source::repositories::AnalysisScanRepo::new(&connection.connection);
    let mut previous = repository
        .list_complete_for_version(crate::analysis_service::ANALYSIS_EXTRACTOR_VERSION)
        .unwrap()
        .pop()
        .expect("complete EVTX checkpoint");
    persistence_source::test_fixtures::remove_complete_analysis_checkpoints(&connection.connection)
        .unwrap();
    previous.extractor_version = "1.3.0".to_string();
    previous.warnings = vec!["[EVTX-CHUNK] System.evtx: uninitialized allocation tail".to_string()];
    repository
        .insert_all_checkpoint_batch(&[], &[], &[previous])
        .unwrap();
    let mut provider_calls = 0;
    let second = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut ignore_progress,
        |_, _| {
            provider_calls += 1;
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(bytes.clone()),
            )))
        },
    )
    .unwrap();
    assert_eq!(provider_calls, 1);
    assert_eq!(second.dto.checkpoint_hit_count, 0);
    assert!(second.dto.warnings.is_empty());
    assert_eq!(second.dto.artifact_count, first.dto.artifact_count);
    assert_eq!(
        second.dto.timeline_event_count,
        first.dto.timeline_event_count
    );
    assert_eq!(
        ArtifactRepo::new(&connection.connection).count().unwrap(),
        first.dto.artifact_count
    );
}

fn insert_event_log_candidate(connection: &(impl SourceWriteAccess + ?Sized), size: u64) {
    let entry = file_entry(
        "system-evtx",
        "Windows/System32/winevt/Logs/System.evtx",
        size,
        false,
    );
    insert_partitioned_file(connection, entry, 2);
}

fn insert_plugin_shaped_candidate(connection: &(impl SourceWriteAccess + ?Sized)) {
    insert_file(
        connection,
        file_entry("plugin-mfx", "[P0]/Evidence/FOO.MFX", 64, false),
    );
}

#[test]
fn plugin_capability_stays_zero_overhead_without_loaded_plugins() {
    let mut connection = source_connection();
    insert_plugin_shaped_candidate(&connection.connection);
    let cancel = AtomicBool::new(false);
    let loader_calls = std::cell::Cell::new(0u32);
    let plugin_loader = || {
        loader_calls.set(loader_calls.get() + 1);
        analysis_plugins::plugin_loader::PluginLoadReport::default()
    };
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};

    let execution = run_analysis_extraction_with_plugin_loader(
        ExtractionTestInput {
            connection: &mut connection.connection,
            case_id: "case-1",
            platform: DataSourcePlatform::Windows,
            categories: &[],
        },
        &cancel,
        &mut ignore_progress,
        |_, _| Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(vec![0u8; 16])),
        &plugin_loader,
    )
    .expect("run without plugins");

    assert_eq!(loader_calls.get(), 1, "loader runs once for a default run");
    assert!(execution
        .dto
        .sections
        .iter()
        .all(|section| section.key != "PluginArtifacts"));
    assert!(execution.plugin_loads.is_empty());
    assert!(execution.plugin_rejections.is_empty());
    assert!(execution.plugin_extract_failures.is_empty());
    assert_eq!(
        ArtifactRepo::new(&connection.connection).count().unwrap(),
        0
    );
}

#[test]
fn plugin_loader_is_never_invoked_when_capability_not_selected() {
    let mut connection = source_connection();
    let cancel = AtomicBool::new(false);
    let plugin_loader = || -> analysis_plugins::plugin_loader::PluginLoadReport {
        panic!("plugin loader must not run for built-in-only selections")
    };
    let mut ignore_progress = |_update: super::ExtractionProgressUpdate| {};

    let execution = run_analysis_extraction_with_plugin_loader(
        ExtractionTestInput {
            connection: &mut connection.connection,
            case_id: "case-1",
            platform: DataSourcePlatform::Windows,
            categories: &["Registry"],
        },
        &cancel,
        &mut ignore_progress,
        |_, _| Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(vec![0u8; 16])),
        &plugin_loader,
    )
    .expect("built-in-only run");

    assert_eq!(execution.dto.sections.len(), 1);
    assert_eq!(execution.dto.sections[0].key, "Registry");
}

#[test]
fn empty_candidate_run_skips_streamed_output_generation() {
    let mut fixture = source_connection();
    let connection = &mut fixture.connection;
    let cancel = AtomicBool::new(false);
    let mut updates = Vec::new();
    let mut collect_progress = |update: super::ExtractionProgressUpdate| updates.push(update);

    let execution = run_analysis_extraction_with_plugin_loader(
        ExtractionTestInput {
            connection,
            case_id: "case-1",
            platform: DataSourcePlatform::Windows,
            categories: &["EventLogs"],
        },
        &cancel,
        &mut collect_progress,
        |_, _| Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(Vec::new())),
        &analysis_plugins::plugin_loader::load_all_report,
    )
    .expect("complete a run that discovered no candidates");

    assert_eq!(execution.dto.artifact_count, 0);
    assert_eq!(execution.dto.timeline_event_count, 0);
    assert_eq!(execution.dto.scanned_count, 0);
    assert_eq!(execution.dto.checkpoint_hit_count, 0);
    assert_eq!(
        execution.dto.status,
        domain::analysis_query::AnalysisParseStatusDto::NotFound
    );
    assert_eq!(execution.dto.sections.len(), 1);
    assert_eq!(execution.dto.sections[0].key, "EventLogs");
    assert_eq!(execution.dto.sections[0].scanned_count, 0);
    assert_eq!(execution.retryable_failure_count, 0);
    assert_eq!(execution.processing_elapsed_ms, 0);
    let result_building = execution
        .work_metrics
        .iter()
        .find(|work| work.stage == domain::analysis_query::AnalysisWorkStageDto::ResultBuilding)
        .expect("empty runs measure result construction");
    assert!(result_building.complete);
    assert!(execution.persistence_elapsed_ms >= result_building.elapsed_ms);
    assert!(updates.iter().any(
        |update| update.phase == domain::analysis_query::AnalysisExtractionPhaseDto::Completed
    ));
    assert!(updates
        .iter()
        .all(|update| update.phase != domain::analysis_query::AnalysisExtractionPhaseDto::Failed));

    let source_dir = fixture._root.path().join("case/sources/source-linux");
    let build_prefix = format!(
        "{}analysis-",
        persistence_source::test_fixtures::SOURCE_BUILD_DIRECTORY_PREFIX
    );
    let build_dirs = std::fs::read_dir(&source_dir)
        .expect("list the source directory")
        .map(|entry| entry.expect("read a source directory entry").file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| name.starts_with(&build_prefix))
        .collect::<Vec<_>>();
    assert!(
        build_dirs.is_empty(),
        "an empty-candidate run must not stage an analysis generation: {build_dirs:?}"
    );
}

#[test]
fn copy_progress_cancellation_stops_the_real_extraction_run() {
    let mut fixture = source_connection();
    insert_event_log_candidate(&fixture.connection, 128);
    let cancel = AtomicBool::new(false);
    let mut preparation_updates = 0;
    let mut progress = |update: super::ExtractionProgressUpdate| {
        if update.phase == domain::analysis_query::AnalysisExtractionPhaseDto::Preparing
            && update.detail == crate::analysis_service::extraction::progress::PREPARING_DETAIL
        {
            preparation_updates += 1;
            if preparation_updates >= 2 {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    };
    let result = run_analysis_extraction_with_plugin_loader(
        ExtractionTestInput {
            connection: &mut fixture.connection,
            case_id: "case-1",
            platform: DataSourcePlatform::Windows,
            categories: &["EventLogs"],
        },
        &cancel,
        &mut progress,
        |_, _| -> CandidateReadResult {
            panic!("candidate content requested after copy cancellation")
        },
        &analysis_plugins::plugin_loader::load_all_report,
    );
    assert!(preparation_updates >= 2);
    assert!(matches!(result, Err(AnalysisServiceError::Cancelled)));
    let source_dir = fixture._root.path().join("case/sources/source-linux");
    assert!(std::fs::read_dir(source_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("source.fjall.build.")
    }));
}

#[test]
fn persisting_progress_cancellation_preserves_the_published_generation() {
    let mut fixture = source_connection();
    let bytes = std::fs::read(testing::fixtures::tiny_system_evtx()).unwrap();
    insert_event_log_candidate(&fixture.connection, bytes.len() as u64);
    let original = persistence_source::runtime::require_source_store(&fixture.connection).unwrap();
    let cancel = AtomicBool::new(false);
    let mut reads = 0;
    let mut progress = |update: super::ExtractionProgressUpdate| {
        if update.phase == domain::analysis_query::AnalysisExtractionPhaseDto::Persisting {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    };
    let result = run_analysis_extraction_with_source(
        &mut fixture.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["EventLogs"],
        &cancel,
        &mut progress,
        |_, _| {
            reads += 1;
            Ok::<CandidateSource, FileServiceError>(CandidateSource::Seekable(Box::new(
                std::io::Cursor::new(bytes.clone()),
            )))
        },
    );
    assert_eq!(reads, 1);
    assert!(matches!(result, Err(AnalysisServiceError::Cancelled)));
    let current = persistence_source::runtime::require_source_store(&fixture.connection).unwrap();
    assert_eq!(current.path(), original.path());
    assert_eq!(ArtifactRepo::new(&fixture.connection).count().unwrap(), 0);
    let source_dir = fixture._root.path().join("case/sources/source-linux");
    assert!(std::fs::read_dir(source_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("source.fjall.build.")
    }));
}

#[test]
fn plugin_reextraction_replaces_outputs_by_exact_extractor_id() {
    let mut connection = source_connection();
    let candidate = output_candidate();
    ArtifactRepo::new(&connection.connection)
        .insert_batch(
            &[
                artifact(
                    "old-plugin-artifact",
                    "web-output",
                    "meow.fixture.good",
                    "0.1.0",
                ),
                artifact("keep-builtin", "web-output", "linux.web.old", "0.9.0"),
                artifact(
                    "other-file-plugin",
                    "other-file",
                    "meow.fixture.good",
                    "0.1.0",
                ),
            ],
            "case-1",
            &candidate.data_source_id,
        )
        .expect("seed previous run outputs");
    TimelineRepo::new(&connection.connection)
        .insert_batch_with_case(
            &[event(
                "old-plugin-event",
                "web-output",
                "meow.fixture.good",
                "0.1.0",
            )],
            "case-1",
        )
        .expect("seed previous run events");

    let capability = crate::analysis_service::capability::find_capability("PluginArtifacts")
        .expect("plugin capability");
    persist_plugin_outcome_for_test(
        &mut connection.connection,
        &candidate,
        capability,
        ExtractionOutcome {
            artifacts: vec![artifact(
                "new-plugin-artifact",
                "web-output",
                "meow.fixture.good",
                "0.2.0",
            )],
            timeline_events: vec![event(
                "new-plugin-event",
                "web-output",
                "meow.fixture.good",
                "0.2.0",
            )],
            warnings: Vec::new(),
            diagnostic_counts: Default::default(),
        },
        &["meow.fixture.good".to_string()],
    )
    .expect("persist plugin outputs");

    let artifact_ids = native_artifact_ids(&connection.connection);
    assert_eq!(
        artifact_ids,
        vec![
            "keep-builtin".to_string(),
            "new-plugin-artifact".to_string(),
            "other-file-plugin".to_string()
        ],
        "exact-id replacement drops only this source's outputs by this plugin"
    );
    let event_ids = native_event_ids(&connection.connection);
    assert_eq!(event_ids, vec!["new-plugin-event".to_string()]);

    let checkpoint_count =
        persistence_source::test_fixtures::count_analysis_checkpoints(&connection.connection)
            .expect("count checkpoints");
    assert_eq!(
        checkpoint_count, 0,
        "plugin candidates record no checkpoints"
    );
}

#[test]
fn magic_probe_reads_only_the_header_budget_and_maps_image_types() {
    let entry = persistence_source::store::FileEntryRecord {
        id: "probe-image".to_string(),
        parent_id: None,
        data_source_id: "source".to_string(),
        path: "[P0]/evidence/photo".to_string(),
        name: "photo".to_string(),
        entry_type: persistence_source::store::CatalogEntryType::File,
        size: Some(4096),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(0),
        unix_mode: None,
    };
    let mut limits = Vec::new();
    let mut reader = |candidate: &EvidenceCandidate, limit: usize| {
        assert_eq!(candidate.category, "ImageMetadataProbe");
        limits.push(limit);
        Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(
            b"\xff\xd8\xff\xe0".to_vec(),
        ))
    };
    {
        let mut probe = super::build_magic_probe(&mut reader);
        assert_eq!(probe(&entry).unwrap(), Some("JPEG"));
    }
    assert_eq!(
        limits,
        vec![infrastructure::constants::IMAGE_MAGIC_HEADER_BYTES]
    );
    assert_eq!(infrastructure::constants::IMAGE_MAGIC_HEADER_BYTES, 32);
}

#[test]
fn magic_probe_ignores_non_image_headers_and_streaming_sources() {
    let entry = persistence_source::store::FileEntryRecord {
        id: "probe-text".to_string(),
        parent_id: None,
        data_source_id: "source".to_string(),
        path: "[P0]/evidence/notes".to_string(),
        name: "notes".to_string(),
        entry_type: persistence_source::store::CatalogEntryType::File,
        size: Some(16),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(0),
        unix_mode: None,
    };
    let mut text_reader = |_: &EvidenceCandidate, _: usize| {
        Ok::<CandidateSource, FileServiceError>(CandidateSource::Bytes(b"plain text".to_vec()))
    };
    let mut text_probe = super::build_magic_probe(&mut text_reader);
    assert_eq!(text_probe(&entry).unwrap(), None);

    let mut streaming_reader = |_: &EvidenceCandidate, _: usize| {
        Ok::<CandidateSource, FileServiceError>(CandidateSource::Reader(Box::new(std::io::empty())))
    };
    let mut streaming_probe = super::build_magic_probe(&mut streaming_reader);
    assert_eq!(streaming_probe(&entry).unwrap(), None);
}

fn image_source_reader(
    bytes: Vec<u8>,
    seekable: bool,
) -> impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult {
    move |candidate, limit| {
        if candidate.category == "ImageMetadataProbe" {
            let available = bytes.len().min(limit);
            return Ok(CandidateSource::Bytes(bytes[..available].to_vec()));
        }
        let cursor = std::io::Cursor::new(bytes.clone());
        if seekable {
            Ok(CandidateSource::Seekable(Box::new(cursor)))
        } else {
            Ok(CandidateSource::Reader(Box::new(cursor)))
        }
    }
}

fn tiff_with_orientation(orientation: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 26];
    bytes[..4].copy_from_slice(b"II*\0");
    bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&0x0112u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&3u16.to_le_bytes());
    bytes[14..18].copy_from_slice(&1u32.to_le_bytes());
    bytes[18..20].copy_from_slice(&orientation.to_le_bytes());
    bytes
}

fn jpeg_with_trailing(trailing: usize) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xd9];
    bytes.extend_from_slice(&vec![0x5a; trailing]);
    bytes
}

#[test]
fn image_metadata_extraction_emits_one_artifact_without_timeline_events() {
    let mut connection = source_connection();
    let bytes = tiff_with_orientation(6);
    insert_file(
        &connection.connection,
        file_entry(
            "image-tiff",
            "evidence/photo.tif",
            bytes.len() as u64,
            false,
        ),
    );
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        image_source_reader(bytes, true),
    )
    .expect("extract image metadata through the seekable range reader");

    assert_eq!(execution.dto.artifact_count, 1);
    assert_eq!(execution.dto.timeline_event_count, 0);
    let artifacts = native_files(&connection.connection);
    assert_eq!(artifacts.len(), 1);
    let artifact = &artifacts[0];
    assert_eq!(artifact.family, "ImageMetadata");
    assert!(!artifact.id.0.is_empty());
    assert_eq!(
        artifact.source_object_id.as_ref().map(|id| id.0.as_str()),
        Some("image-tiff")
    );
    assert_eq!(
        artifact.extractor_id.as_deref(),
        Some("image.metadata.container")
    );
    assert_eq!(
        artifact.extractor_version.as_deref(),
        Some(crate::analysis_service::capability::IMAGE_METADATA_EXTRACTOR_VERSION)
    );
    assert_eq!(artifact.attrs["format"], serde_json::json!("tiff"));
    assert_eq!(artifact.attrs["orientation"], serde_json::json!(6));
    assert!(!artifact.attrs["exifBlocks"]
        .as_array()
        .expect("exif blocks")
        .is_empty());
    assert_eq!(
        artifact.attrs["structure"]["truncated"],
        serde_json::json!(false)
    );
    assert!(native_events(&connection.connection).is_empty());
}

#[test]
fn clean_image_writes_a_checkpoint_and_skips_the_second_extraction() {
    let mut connection = source_connection();
    let bytes = vec![0xff, 0xd8, 0xff, 0xd9];
    insert_file(
        &connection.connection,
        file_entry("image-clean", "evidence/clean.jpg", 4, false),
    );
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};
    let structure_opens = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = structure_opens.clone();
    let mut reader = move |candidate: &EvidenceCandidate, limit: usize| {
        if candidate.category == "ImageMetadataProbe" {
            let available = bytes.len().min(limit);
            return Ok(CandidateSource::Bytes(bytes[..available].to_vec()));
        }
        counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(CandidateSource::Seekable(Box::new(std::io::Cursor::new(
            bytes.clone(),
        ))))
    };

    let first = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        &mut reader,
    )
    .expect("first image metadata run");
    assert_eq!(first.dto.artifact_count, 0);
    assert_eq!(
        structure_opens.load(std::sync::atomic::Ordering::Relaxed),
        1
    );

    let second = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        &mut reader,
    )
    .expect("second image metadata run");
    assert_eq!(second.dto.artifact_count, 0);
    assert_eq!(
        structure_opens.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "a clean scan checkpoint must skip re-extraction"
    );
    assert!(native_files(&connection.connection).is_empty());
}

#[test]
fn changed_image_content_replaces_the_previous_artifact() {
    let mut connection = source_connection();
    let first_bytes = jpeg_with_trailing(5);
    let mut entry = file_entry(
        "image-jpeg",
        "evidence/photo.jpg",
        first_bytes.len() as u64,
        false,
    );
    insert_file(&connection.connection, entry.clone());
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};

    let first = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        image_source_reader(first_bytes, true),
    )
    .expect("first image metadata run");
    assert_eq!(first.dto.artifact_count, 1);

    let second_bytes = jpeg_with_trailing(9);
    entry.size = Some(second_bytes.len() as u64);
    entry.modified_at = Some(Utc::now());
    publish_catalog_change(&connection.connection, entry);
    let second = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        image_source_reader(second_bytes, true),
    )
    .expect("second image metadata run");

    assert_eq!(second.dto.artifact_count, 1);
    let artifacts = native_files(&connection.connection);
    assert_eq!(artifacts.len(), 1, "prefix replacement must not accumulate");
    assert_eq!(
        artifacts[0].attrs["structure"]["trailingBytes"],
        serde_json::json!(9)
    );
}

#[test]
fn trailing_image_data_records_findings_and_hashes() {
    let mut connection = source_connection();
    let bytes = jpeg_with_trailing(7);
    insert_file(
        &connection.connection,
        file_entry(
            "image-trailing",
            "evidence/carved.jpg",
            bytes.len() as u64,
            false,
        ),
    );
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        image_source_reader(bytes, true),
    )
    .expect("extract trailing image data");

    assert_eq!(execution.dto.artifact_count, 1);
    let artifacts = native_files(&connection.connection);
    let structure = artifacts[0].attrs["structure"]
        .as_object()
        .expect("structure object");
    assert_eq!(structure["trailingBytes"], serde_json::json!(7));
    assert_eq!(
        structure["findings"][0]["code"],
        serde_json::json!("image.trailing-data")
    );
    assert!(structure["hashes"]["wholeFileSha256"].is_string());
    assert!(structure["hashes"]["trailingSha256"].is_string());
    assert_eq!(
        structure["hashes"]["trailingHashedBytes"],
        serde_json::json!(7)
    );
}

#[test]
fn non_seekable_image_reader_falls_back_within_the_buffer_limit() {
    let mut connection = source_connection();
    let bytes = jpeg_with_trailing(4);
    insert_file(
        &connection.connection,
        file_entry(
            "image-streamed",
            "evidence/streamed.jpg",
            bytes.len() as u64,
            false,
        ),
    );
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        image_source_reader(bytes, false),
    )
    .expect("analyse a streamed image within the buffered fallback limit");

    assert_eq!(execution.dto.artifact_count, 1);
    assert_eq!(execution.retryable_failure_count, 0);
}

#[test]
fn deferred_image_analysis_opens_and_parses_on_a_worker() {
    let mut connection = source_connection();
    let bytes = jpeg_with_trailing(7);
    insert_file(
        &connection.connection,
        file_entry(
            "deferred-image",
            "evidence/worker.jpg",
            bytes.len() as u64,
            false,
        ),
    );
    let coordinator = std::thread::current().id();
    let opened = std::sync::Arc::new(AtomicBool::new(false));
    let observed = opened.clone();
    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &AtomicBool::new(false),
        &mut |_| {},
        move |candidate: &EvidenceCandidate, limit| {
            if candidate.category == "ImageMetadataProbe" {
                return Ok(CandidateSource::Bytes(
                    bytes[..bytes.len().min(limit)].to_vec(),
                ));
            }
            let bytes = bytes.clone();
            let observed = observed.clone();
            Ok(CandidateSource::Deferred(Box::new(move || {
                assert_ne!(std::thread::current().id(), coordinator);
                observed.store(true, std::sync::atomic::Ordering::Release);
                Ok(CandidateSource::Bytes(bytes))
            })))
        },
    )
    .unwrap();
    assert!(opened.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(execution.retryable_failure_count, 0);
    assert_eq!(execution.dto.artifact_count, 1);
    assert_eq!(
        native_files(&connection.connection)[0].attrs["structure"]["trailingBytes"],
        7
    );
}

#[test]
fn oversized_streamed_image_is_deferred_without_failing_the_run() {
    let mut connection = source_connection();
    let bytes = jpeg_with_trailing(4);
    insert_file(
        &connection.connection,
        file_entry(
            "image-oversized-stream",
            "evidence/huge.jpg",
            evidence_access::file_service::BUFFER_FALLBACK_LIMIT as u64 + 1,
            false,
        ),
    );
    let cancel = AtomicBool::new(false);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};

    let execution = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        image_source_reader(bytes, false),
    )
    .expect("defer an oversized streamed image");

    assert_eq!(execution.retryable_failure_count, 0);
    assert_eq!(execution.dto.diagnostic_counts.capability_limits, 1);
    assert_eq!(
        execution.dto.status,
        domain::analysis_query::AnalysisParseStatusDto::Partial
    );
    assert!(execution
        .dto
        .warnings
        .iter()
        .any(|warning| warning.contains("buffered fallback limit")));
    assert!(native_files(&connection.connection).is_empty());
}

#[test]
fn cancelled_image_metadata_run_returns_cancelled() {
    let mut connection = source_connection();
    let cancel = AtomicBool::new(true);
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};

    let result = run_analysis_extraction_with_source(
        &mut connection.connection,
        "case-1",
        DataSourcePlatform::Windows,
        &["ImageMetadata"],
        &cancel,
        &mut ignore_progress,
        |_, _| -> CandidateReadResult { panic!("reader must not be called") },
    );

    assert!(matches!(result, Err(AnalysisServiceError::Cancelled)));
}
#[test]
fn systemd_dependency_paths_include_root_aliases_and_exclude_postfix_sockets() {
    use crate::analysis_service::candidates::preparation::is_systemd_dependency_path;

    for path in ["/usr", "/usr/lib", "/usr/local", "/lib", "/etc", "/run"] {
        assert!(is_systemd_dependency_path(path));
    }
    for path in [
        "/var/spool/postfix/private/local",
        "/var/spool/postfix/public/qmgr",
        "/var/cache/lib",
        "/home/etc",
    ] {
        assert!(!is_systemd_dependency_path(path));
    }
    assert!(is_systemd_dependency_path(
        "/usr/lib/systemd/system/postfix.service",
    ));
}
