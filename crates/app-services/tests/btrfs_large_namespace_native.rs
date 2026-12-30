use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::cases as case_service;
use domain::structure::{
    NamespaceFilter, NamespaceOrdering, NamespaceQuery, ReadPriority, StructureAttemptRef,
    StructureResourcePolicy,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::FileNamespaceSnapshot;
use source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID;
use source_kernel::source_runtime::FILE_NAMESPACE_PROJECTION;
use source_reconstruction::cluster_service;
use structure_runtime::structure_runtime::NamespaceFileVerifier;
use structure_runtime::structure_runtime::NamespaceRun;
use structure_runtime::structure_runtime::NamespaceRunMode;
use structure_runtime::structure_runtime::NamespaceRunRequest;
#[path = "../../structure-runtime/tests/support/namespace_processing.rs"]
mod namespace_processing;
use namespace_processing::validate_namespace_for_processing;

#[path = "support/native_member_catalog.rs"]
mod native_member_catalog;
#[path = "support/native_source_processing.rs"]
mod native_source_processing;
#[path = "support/resource_admission_log.rs"]
mod resource_admission_log;

fn query(rows: u32) -> NamespaceQuery {
    NamespaceQuery {
        filters: BTreeSet::from([NamespaceFilter::EntryKind {
            native_kind: "file".into(),
        }]),
        fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
        ordering: NamespaceOrdering::Native {
            ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
        },
        page_size: rows,
        cursor: None,
    }
}

#[test]
fn native_4097_nonempty_files_import_page_select_and_read_against_restored_oracle() {
    resource_admission_log::init();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-large-pool");
    let parent =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces/btrfs-large");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let images = workspace.path().join("images");
    std::fs::create_dir(&images).unwrap();
    let image_hashes = std::fs::read_to_string(fixtures.join("images.sha256")).unwrap();
    for (index, oracle) in image_hashes.lines().enumerate() {
        let image = images.join(format!("member-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(fixtures.join(format!("member-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&image).unwrap(),
        )
        .unwrap();
        let mut actual = Sha256::new();
        let mut file = File::open(&image).unwrap();
        let mut buffer = vec![0u8; 1024 * 1024];
        loop {
            let count = file.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            actual.update(&buffer[..count]);
        }
        assert_eq!(
            hex::encode(actual.finalize()),
            oracle.split_whitespace().next().unwrap()
        );
    }
    let import = cluster_service::plan_linux_evidence_set_import(
        &images,
        Some("Btrfs large namespace".into()),
    )
    .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let collection = import.prepare_shared_sources(&cancel).unwrap();
    assert_eq!(collection.btrfs_pools().len(), 1);
    let configs = import
        .member_import_configs_from_plan(collection.clone())
        .unwrap();
    let case =
        case_service::create_case(workspace.path(), "4097 native Btrfs files", None).unwrap();
    let mut connection = case.write_session().unwrap();
    cluster_service::register_linux_evidence_set_import(&*connection, &case.meta.id, &import)
        .unwrap();
    cluster_service::write_linux_evidence_set_manifest(&case.case_root, &import).unwrap();
    for config in configs {
        let job = JobRepo::new(&*connection)
            .create(&case.meta.id.0, "Native Btrfs member")
            .unwrap();
        let (_, catalog) = native_member_catalog::build(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            config,
            &job,
            &cancel,
        );
        assert_eq!(catalog.counts.failed, 0);
    }
    let inputs = persistence_sqlite::repositories::DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap()
        .iter()
        .map(|source| {
            SourceRevisionRepo::new(&*connection)
                .current(&case.meta.id.0, &source.id.0)
                .unwrap()
                .0
        })
        .collect::<Vec<_>>();
    let source = source_reconstruction::storage::materialize_btrfs_pool_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &collection.btrfs_pools()[0],
        &inputs,
        &cancel,
        None,
        None,
    )
    .unwrap();
    let source = &source;
    let reference = SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &source.id.0)
        .unwrap()
        .0;
    native_source_processing::execute(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &source.id,
        &cancel,
    );
    let proof = validate_namespace_for_processing(&case.case_root, &reference, &cancel).unwrap();
    proof.validate().unwrap();
    drop(proof);
    let mut namespace = FileNamespaceSnapshot::open(
        &case.case_root,
        reference.clone(),
        query(512),
        None,
        1024 * 1024,
    )
    .unwrap();
    let mut cursor = None;
    let mut ids = BTreeSet::new();
    let mut selected = None;
    let mut pages = 0;
    loop {
        let page = namespace.page(cursor.as_deref()).unwrap();
        assert_eq!(page.first_ordinal, ids.len() as u64);
        for entry in page.entries {
            assert!(entry.size.is_some_and(|size| size > 0));
            assert!(ids.insert(entry.id.clone().0));
            if entry.name == "entry-04096.txt" {
                selected = Some(entry);
            }
        }
        pages += 1;
        cursor = page.next_cursor;
        if cursor.is_none() {
            assert!(page.eof_witness.is_some());
            break;
        }
    }
    assert_eq!(ids.len(), 4097);
    assert_eq!(pages, 9);
    let selected = selected.unwrap();
    let mut single = FileNamespaceSnapshot::open(
        &case.case_root,
        reference.clone(),
        query(1),
        Some(&selected.id.0),
        1024 * 1024,
    )
    .unwrap();
    let selected_page = single.page(None).unwrap();
    assert_eq!(selected_page.entries.len(), 1);
    assert_eq!(selected_page.entries[0].id, selected.id);
    assert!(selected_page.eof_witness.is_some());
    drop(single);
    drop(namespace);
    let policy = StructureResourcePolicy {
        bytes: 32 * 1024 * 1024,
        readers: 1,
        handles: 4,
        cpu: 1,
        io_domains: 1,
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 512,
        page_rows: 512,
        page_bytes: 1024 * 1024,
    };
    let verifier = NamespaceFileVerifier::new(
        &*connection,
        &case.case_root,
        reference.clone(),
        StructureAttemptRef {
            attempt_id: "selected-file".into(),
            owner: "native-btrfs-large-test".into(),
        },
        &policy,
        &cancel,
    )
    .unwrap();
    let proof = verifier
        .verify(
            &*connection,
            &case.case_root,
            &selected,
            None,
            &policy,
            &cancel,
        )
        .unwrap();
    let expected = std::fs::read_to_string(fixtures.join("files.sha256"))
        .unwrap()
        .lines()
        .find(|line| line.ends_with("evidence/entry-04096.txt"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(proof.receipt().output_sha256, expected);
    assert_eq!(proof.receipt().bytes_verified, selected.size.unwrap());
    drop(proof);
    drop(verifier);
    let oracle_text = std::fs::read_to_string(fixtures.join("files.sha256")).unwrap();
    let oracle = oracle_text
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            let digest = fields.next().unwrap().to_owned();
            let path = fields.next().unwrap().to_owned();
            (path, digest)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut traversal_policy = policy;
    traversal_policy.bytes = 64 * 1024 * 1024;
    traversal_policy.page_bytes = 8 * 1024 * 1024;
    let mut traversal = NamespaceRun::open(
        &mut connection,
        &case.case_root,
        NamespaceRunRequest {
            source: reference.clone(),
            query: query(512),
            root_id: None,
            mode: NamespaceRunMode::VerifyContent { ranges: None },
            policy: traversal_policy,
            run_id: "native-all-files".into(),
            attempt: StructureAttemptRef {
                attempt_id: "deep-pages".into(),
                owner: "native-large".into(),
            },
        },
    )
    .unwrap();
    let mut verified = BTreeSet::new();
    while traversal
        .advance(&mut connection, &case.case_root, &cancel)
        .unwrap()
    {
        let output = traversal.report().last_output.unwrap();
        let result = persistence_source::analysis_results::read_analysis_result(
            &case.case_root,
            &reference,
            &output.receipt_id,
        )
        .unwrap();
        let entries: Vec<domain::FileEntry> =
            serde_json::from_value(result.output["page"]["entries"].clone()).unwrap();
        let receipts: Vec<domain::structure::VerificationReceipt> =
            serde_json::from_value(result.output["fileReceipts"].clone()).unwrap();
        assert_eq!(entries.len(), receipts.len());
        for (entry, receipt) in entries.iter().zip(&receipts) {
            assert!(verified.insert(entry.id.0.clone()));
            let path = entry
                .path
                .strip_prefix("[P0]/")
                .unwrap_or(&entry.path)
                .trim_start_matches('/');
            assert_eq!(&receipt.output_sha256, oracle.get(path).unwrap());
        }
    }
    assert_eq!(verified.len(), 4097);
    assert_eq!(traversal.report().checkpoint.verified_objects, 4097);
    assert!(traversal.report().checkpoint.eof);
    drop(traversal);
    case_service::delete_data_source_in(&mut connection, &case.case_root, &source.id.0).unwrap();
}
