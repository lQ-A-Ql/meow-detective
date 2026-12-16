use std::{
    collections::BTreeSet,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::cases as case_service;
use app_services::import::StructureRunCapabilityPort;
use domain::{DataSourcePlatform, EntryType};
use evidence_core::FileSystemReader;
use import_core::catalog::ImportProfiler;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;

#[path = "unified_import_fixture.rs"]
mod unified_import;

pub fn assert_directory(image: &Path, name: &str, require_children: bool) {
    let mut reader = image_e01::E01Reader::open(image).unwrap();
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader).unwrap();
    let ntfs = probe
        .candidates
        .iter()
        .find(|candidate| {
            candidate.kind == evidence_access::datasource_service::ImageFilesystemKind::Ntfs
        })
        .expect("Liu Yang sample NTFS partition");
    let partition = ntfs.partition_index.expect("partition identity");
    let filesystem = fs_ntfs::NtfsReader::open(
        Box::new(image_e01::E01Reader::open(image).unwrap()),
        ntfs.offset,
    )
    .unwrap();
    let expected = filesystem
        .list_children(name)
        .unwrap()
        .into_iter()
        .map(|entry| entry.name)
        .collect::<BTreeSet<_>>();
    if require_children {
        assert!(!expected.is_empty());
    }
    drop(filesystem);
    drop(reader);
    let workspace = tempfile::tempdir().unwrap();
    let active =
        case_service::create_case(workspace.path(), "liuyang-parallel-catalog", None).unwrap();
    let profiler = ImportProfiler::default();
    let capabilities =
        StructureRunCapabilityPort::ordinary().with_import_profiler(profiler.clone());
    active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let job = JobRepo::new(connection).create(&active.meta.id.0, "NTFS catalog")?;
            let configuration = import_precheck::prepare_import_source_config_from_path(
                image.to_str().expect("fixture path must be UTF-8"),
                DataSourcePlatform::Windows,
            )
            .unwrap();
            unified_import::execute(
                connection,
                &active.meta.id,
                &active.case_root,
                configuration,
                &job,
                unified_import::ImportSettings {
                    cancel: &Arc::new(AtomicBool::new(false)),
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    capabilities: &capabilities,
                },
            )?;
            let sources = DataSourceRepo::new(connection).find_by_case(&active.meta.id)?;
            assert_eq!(sources.len(), 1);
            let source = &sources[0];
            let ready = source_kernel::source_db::open_ready_source_read_only_by_id(
                connection,
                &active.case_root,
                &active.meta.id,
                &source.id,
            )
            .unwrap();
            let repository = FileRepo::new(&ready.connection);
            let entries = repository.find_by_data_source(&source.id)?;
            assert!(
                entries
                    .iter()
                    .filter(|entry| entry.entry_type == EntryType::File)
                    .count()
                    > 1000
            );
            assert!(
                entries
                    .iter()
                    .filter(|entry| entry.entry_type == EntryType::Directory)
                    .count()
                    > 10
            );
            let directory = entries
                .iter()
                .find(|entry| {
                    entry.entry_type == EntryType::Directory
                        && entry.name.eq_ignore_ascii_case(name)
                        && persistence_source::repositories::partition_index(
                            &ready.connection,
                            &entry.id.0,
                        )
                        .unwrap()
                            == Some(partition)
                })
                .expect("published NTFS directory");
            let actual = repository
                .find_children(&directory.id)?
                .into_iter()
                .map(|entry| entry.name)
                .collect::<BTreeSet<_>>();
            assert!(
                expected.is_subset(&actual),
                "expected={expected:?}; actual={actual:?}"
            );
            let report = profiler.report();
            assert!(report.samples.iter().any(|sample| {
                sample.partition_index == Some(partition)
                    && sample.mft_readers_actual.is_some_and(|readers| readers > 0)
            }));
            Ok(())
        })
        .unwrap();
}
