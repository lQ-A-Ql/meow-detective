use domain::DataSourceKind;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

#[test]
#[ignore = "requires FORENSICS_K8S_RETAINED_CASE_ROOT with completed Linux artifact analysis"]
fn retained_kubernetes_catalog_contains_resolved_kubelet_units() {
    let root = std::path::PathBuf::from(
        std::env::var_os("FORENSICS_K8S_RETAINED_CASE_ROOT").expect("retained case"),
    );
    let case = persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let case_id = domain::CaseId(
        persistence_sqlite::repositories::case_repo::CaseRepo::new(&case)
            .list_all()
            .unwrap()
            .first()
            .expect("retained case")
            .id
            .0
            .clone(),
    );
    let mut resolved = std::collections::BTreeSet::new();
    for source in DataSourceRepo::new(&case).find_by_case(&case_id).unwrap() {
        if source.kind != DataSourceKind::LvmLogicalVolume {
            continue;
        }
        let control =
            persistence_source::SourceReadSession::open_registered(&case, &root, &source.id)
                .unwrap();
        persistence_source::repositories::artifact_repo::ArtifactRepo::new(&control)
            .visit_by_family(Some("LinuxSystemConfig"), |artifact| {
                let text = |key: &str| artifact.attrs.get(key).and_then(serde_json::Value::as_str).unwrap_or_default();
                if text("name") == "kubelet.service" || text("sourcePath").contains("kubelet.service") {
                    eprintln!("kubelet inventory source_id={} source={} path={} kind={} name={} unit_file={} state={} diagnostic={:?} overlay={:?}",
                        source.id.0, source.name, text("sourcePath"), text("configKind"), text("name"), text("unitFile"), text("state"),
                        artifact.attrs.get("diagnostic"), artifact.attrs.get("overlayContext"));
                    if text("configKind") == "systemdServiceUnit"
                        && text("name") == "kubelet.service" && !text("unitFile").is_empty()
                        && !artifact.attrs.contains_key("diagnostic") && !artifact.attrs.contains_key("overlayContext")
                    {
                        resolved.insert(source.id.0.clone());
                    }
                }
                Ok(())
            }).unwrap();
    }
    assert!(
        resolved.len() >= 3,
        "the master and both workers require resolved kubelet units: {resolved:?}"
    );
}
