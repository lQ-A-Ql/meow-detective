#[path = "support/source_header.rs"]
mod source_header;

use domain::{CaseId, CaseMeta};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use source_reconstruction::cluster_service::plan_linux_evidence_set_import;
use source_reconstruction::storage::materialize_mdraid_array_with_guard;
use std::time::Instant;
#[test]
#[ignore = "requires FORENSICS_PVE_CLUSTER_ROOT real mdraid Btrfs E01 directory"]
fn mdraid_btrfs_catalog_materializes_to_completion() {
    let root = std::env::var_os("FORENSICS_PVE_CLUSTER_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set FORENSICS_PVE_CLUSTER_ROOT");
    let plan = plan_linux_evidence_set_import(&root, Some("mdraid-btrfs".into()))
        .expect("plan Linux evidence set");
    let members = plan
        .members
        .iter()
        .map(|member| {
            evidence_access::datasource_service::LvmDiscoverySource::new(
                &member.source_path,
                member.source_kind.clone(),
            )
        })
        .collect::<Vec<_>>();
    let array = discover_mdraid_for_test(&members)
        .expect("discover MD RAID")
        .into_iter()
        .find(|array| array.name == "mac:0")
        .expect("discover mac:0");

    let scratch =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces");
    std::fs::create_dir_all(&scratch).expect("test workspace directory");
    let temporary = tempfile::tempdir_in(scratch).expect("temporary directory");
    let case_root = temporary.path().join("case");
    std::fs::create_dir_all(&case_root).expect("case root");
    let mut conn = persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db"))
        .expect("case database");
    conn.run_migrations().expect("case migrations");
    let case_id = CaseId("mdraid-btrfs-materialization".into());
    let now = chrono::Utc::now();
    CaseRepo::new(&conn)
        .create(&CaseMeta {
            id: case_id.clone(),
            name: "MD RAID Btrfs".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: now,
            updated_at: now,
        })
        .expect("create case");

    let started = Instant::now();
    let mut inputs = Vec::new();
    for (index, content) in array.source_content.iter().enumerate() {
        let content = content.physical_manifest().unwrap();
        let source = domain::DataSource {
            id: domain::DataSourceId(format!("physical-{index}")),
            name: format!("Physical {index}"),
            kind: content.source_kind.clone(),
            source_path: std::path::PathBuf::from(&content.source_path),
            imported_at: chrono::Utc::now(),
            provenance: Default::default(),
        };
        DataSourceRepo::new(&conn)
            .insert_with_storage(
                &case_id,
                &source,
                &persistence_source::control::source_storage(&source.id.0, None, None),
            )
            .unwrap();
        let reference = persistence_sqlite::repositories::SourceRevisionRepo::new(&conn)
            .bind(
                &case_id.0,
                &source.id.0,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId("btrfs".into()),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )
            .unwrap();
        inputs.push(reference);
    }
    let source = materialize_mdraid_array_with_guard(
        &mut conn,
        &case_root,
        &case_id,
        &array,
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .expect("materialize MD RAID Btrfs");
    let elapsed = started.elapsed();
    let source_path = persistence_source::control::source_db_path(&case_root, &source.id);
    let source_conn = persistence_source::SourceReadSession::open_at_path(&source_path)
        .expect("open source database");
    let count = FileRepo::new(&source_conn)
        .count_by_data_source(&source.id)
        .expect("count catalog records");
    let native = persistence_source::runtime::open_source_read_only(&case_root, &source.id.0)
        .expect("open published Fjall source");
    let snapshot = native.snapshot();
    let partitions = native
        .partition_list_by_source(
            &snapshot,
            &source.id.0,
            None,
            persistence_source::store::ScanDirection::Forward,
            10,
        )
        .expect("read persisted partition metadata");
    assert_eq!(partitions.records.len(), 1);
    assert_eq!(partitions.records[0].partition_index, 1);
    assert_eq!(partitions.records[0].filesystem.as_deref(), Some("Btrfs"));
    assert!(native
        .partition_projection_complete(&snapshot, &source.id.0)
        .expect("verify partition projection marker"));
    assert!(native
        .source_projection_complete(&snapshot, &source.id.0)
        .expect("verify source projection marker"));
    assert!(FileRepo::new(&source_conn)
        .find_data_source_location(&source.id)
        .expect("read source-local location")
        .is_some());
    let tree =
        evidence_access::file_service::get_file_tree_for_case(&conn, &case_root, &case_id, false)
            .expect("browseable case tree");
    assert!(
        tree.iter()
            .any(|node| node.data_source_id.as_deref() == Some(source.id.0.as_str())),
        "case tree should expose the MD RAID source"
    );
    let entry = FileRepo::new(&source_conn)
        .find_by_partition_and_path(&source.id, 1, "@rootfs/etc/passwd")
        .expect("look up passwd")
        .expect("passwd entry");
    let header = source_header::read(&conn, &case_root, &case_id, &source.id, &entry.id, 256)
        .expect("read MD RAID preview header");
    assert!(
        !header.is_empty() && header.windows(5).any(|window| window == b"root:"),
        "preview should read /etc/passwd through the published MD RAID source"
    );
    let storage = DataSourceRepo::new(&conn)
        .find_storage(&source.id)
        .expect("read storage")
        .expect("source storage");
    let rss_mb = import_core::processing::current_rss_mb();
    let peak_rss_mb = import_core::processing::peak_rss_mb();
    eprintln!(
        "MD RAID Btrfs: records={count} elapsed_ms={} state={} rss_mb={rss_mb} peak_rss_mb={peak_rss_mb}",
        elapsed.as_millis(),
        storage.import_state
    );
    assert!(count > 1_000, "catalog should contain a materialized tree");
    assert_eq!(storage.import_state, "ready");
}

fn discover_mdraid_for_test(
    sources: &[evidence_access::datasource_service::LvmDiscoverySource],
) -> Result<
    Vec<evidence_access::storage_pools::MdRaidArrayPlan>,
    evidence_access::storage_pools::MdRaidPlanError,
> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = evidence_access::datasource_service::ImageCollectionPlan::prepare(sources, &cancel)?;
    evidence_access::storage_pools::discover_mdraid_from_collection(&plan, &cancel)
}
