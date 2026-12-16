use std::{path::PathBuf, sync::Arc};

use ceph_reconstruction::ceph_reconstruction::build_derived_rbd_runtime;
use domain::DataSourceKind;
use evidence_access::file_service::{SourceReadContext, SourceReadSession};
use persistence_source::control as source_db;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_rbd_read_sessions_reuse_runtime_and_preserve_complete_file_bytes() {
    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let case_conn = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseRepo::new(&case_conn).list_all().unwrap().remove(0);
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case.id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::CephRbd)
        .unwrap();
    let control =
        persistence_source::SourceReadSession::open_registered(&case_conn, &root, &source.id)
            .unwrap();
    let file = super::find_file_by_linux_suffix(&control, &source.id, "/etc/passwd").unwrap();
    let global = source_db::GlobalFileId::new(source.id.clone(), file.clone()).encode();
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        &case_conn, &root, &case.id, &global.0,
    )
    .unwrap()
    .evidence_ref;
    let preview = app_services::evidence::EvidenceService::new(
        Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default()),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let handle = preview
        .open(&case_conn, &root, &case.id, &reference, None)
        .unwrap();
    let expected = preview
        .read(
            &case.id,
            &domain::evidence_io::FileRangeRequest {
                handle_id: handle.info.handle_id.clone(),
                offset: 0,
                length: 1_048_576,
            },
        )
        .unwrap()
        .range
        .raw_bytes;
    preview.close(&case.id, &handle.info.handle_id).unwrap();
    assert!(expected.windows(5).any(|bytes| bytes == b"root:"));
    let runtime =
        Arc::new(build_derived_rbd_runtime(&case_conn, &root, &case.id, &source.id).unwrap());
    let mut session = SourceReadSession::open_bound(&root, runtime.read_scope().clone())
        .unwrap()
        .configured(|context| context.with_derived_rbd_runtime(runtime.clone()))
        .unwrap();
    for _ in 0..4 {
        assert_eq!(
            session
                .with_context(|context| context.read_file_header_by_id(&file, 1_048_576))
                .unwrap(),
            expected
        );
        assert_eq!(
            session.filesystem_read_metrics().filesystem_open_operations,
            1
        );
    }
    let parent = runtime
        .read_scope()
        .dependencies()
        .iter()
        .find(|reference| reference.source_id != source.id.0)
        .expect("derived RBD depends on a registered parent source");
    let foreign = persistence_source::SourceReadSession::open_registered(
        &case_conn,
        &root,
        &domain::DataSourceId(parent.source_id.clone()),
    )
    .unwrap();
    assert!(SourceReadContext::new_bound(
        &foreign,
        &case_conn,
        &root,
        runtime.read_scope().clone(),
    )
    .is_err());
    assert!(runtime.read_metrics().read_plan_session_initializations <= 3);
}
