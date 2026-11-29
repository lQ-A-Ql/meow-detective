use std::{path::PathBuf, sync::Arc};

use app_services::{
    ceph_reconstruction::build_derived_rbd_runtime,
    file_service::{PreparedSourceReadState, SourceReadContext},
    source_db,
};
use domain::DataSourceKind;
use persistence_sqlite::repositories::{case_repo::CaseRepo, datasource_repo::DataSourceRepo};

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_rbd_prepared_contexts_reuse_runtime_and_preserve_complete_file_bytes() {
    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let case_conn = app_services::connection::open_existing_case_db(&root.join("app.db")).unwrap();
    let case = CaseRepo::new(&case_conn).list_all().unwrap().remove(0);
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case.id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::CephRbd)
        .unwrap();
    let control =
        source_db::open_registered_source_db_read_only(&case_conn, &root, &source.id).unwrap();
    let file = super::find_file_by_linux_suffix(&control, &source.id, "/etc/passwd").unwrap();
    let global = source_db::GlobalFileId::new(source.id.clone(), file.clone()).encode();
    let handle = app_services::file_service::open_file_handle_for_case(
        &case_conn, &root, &case.id, &global.0,
    )
    .unwrap();
    let expected = app_services::file_service::read_file_range_for_source_case(
        &case_conn,
        &root,
        &case.id,
        &transport::dto::ViewerRangeRequestDto {
            handle_id: handle.handle_id,
            offset: 0,
            length: 1_048_576,
        },
    )
    .unwrap()
    .raw_bytes
    .unwrap();
    assert!(expected.windows(5).any(|bytes| bytes == b"root:"));
    let runtime =
        Arc::new(build_derived_rbd_runtime(&case_conn, &root, &case.id, &source.id).unwrap());
    let mut state =
        PreparedSourceReadState::new(case.id.0.clone(), source.id.clone(), runtime.clone());
    for _ in 0..4 {
        let mut context = SourceReadContext::new(&control, &case_conn, &root, &case.id, &source.id)
            .with_prepared_rbd_state(state)
            .unwrap();
        assert_eq!(
            context.read_file_header_by_id(&file, 1_048_576).unwrap(),
            expected
        );
        assert_eq!(
            context.filesystem_read_metrics().filesystem_open_operations,
            1
        );
        state = context.into_prepared_rbd_state().unwrap();
    }
    let foreign = domain::DataSourceId("another-source".into());
    assert!(
        SourceReadContext::new(&control, &case_conn, &root, &case.id, &foreign)
            .with_prepared_rbd_state(state)
            .is_err()
    );
    assert!(runtime.read_metrics().read_plan_session_initializations <= 3);
}
