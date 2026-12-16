use source_kernel::active_case::ActiveCase;

pub fn assert_states(active: &ActiveCase, artifacts: domain::capability::CapabilityState) {
    let connection = persistence_sqlite::CaseReadSession::open(&active.db_path()).unwrap();
    let matrix = app_services::capability_service::derive_capability_matrix(
        &connection,
        &active.case_root,
        &active.meta.id,
    )
    .unwrap();
    for row in matrix.sources.iter().filter(|row| {
        matches!(
            row.capability,
            domain::capability::CapabilityKind::Artifacts
                | domain::capability::CapabilityKind::Timeline
        )
    }) {
        let expected = if row.capability == domain::capability::CapabilityKind::Artifacts {
            artifacts
        } else {
            domain::capability::CapabilityState::Ready
        };
        assert_eq!(row.state, expected, "{row:?}");
    }
}
