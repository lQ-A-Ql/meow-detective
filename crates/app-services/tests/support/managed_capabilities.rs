use source_kernel::active_case::ActiveCase;

pub fn assert_states(active: &ActiveCase, artifacts: transport::dto::CapabilityStateDto) {
    let connection = persistence_sqlite::open_existing(&active.db_path()).unwrap();
    let matrix = app_services::capability_service::derive_capability_matrix(
        &connection,
        &active.case_root,
        &active.meta.id,
    )
    .unwrap();
    for row in matrix.sources.iter().filter(|row| {
        matches!(
            row.capability,
            transport::dto::CapabilityKindDto::Artifacts
                | transport::dto::CapabilityKindDto::Timeline
        )
    }) {
        let expected = if row.capability == transport::dto::CapabilityKindDto::Artifacts {
            artifacts
        } else {
            transport::dto::CapabilityStateDto::Ready
        };
        assert_eq!(row.state, expected, "{row:?}");
    }
}
