#[path = "support/structure_run_query_fixture.rs"]
mod fixture;

use domain::structure_query::{RunRequest, MAX_RUN_PAGE_BYTES};
use structure_runtime::structure_run_query_service::{
    StructureRunQueryError, StructureRunQueryService,
};

#[test]
fn actual_query_rejects_a_case_change_and_keeps_the_stored_owner() {
    let fixture = fixture::Fixture::new();
    let service = StructureRunQueryService::new();
    let active = fixture.readonly("case-a");
    let summary = service
        .get_run(
            &active,
            &RunRequest {
                case_id: "case-a".into(),
                run_id: "run-a".into(),
            },
        )
        .unwrap();
    assert_eq!(summary.reference.case_id, "case-a");
    assert_eq!(summary.reference.attempt_id, fixture.owner.attempt_id);
    assert!(matches!(
        service.get_run(
            &active,
            &RunRequest {
                case_id: "case-b".into(),
                run_id: "run-a".into()
            }
        ),
        Err(StructureRunQueryError::Unavailable)
    ));
}

#[test]
fn actual_bounded_pages_keep_every_target_when_the_binary_budget_stops_a_batch() {
    let fixture = fixture::Fixture::new();
    for target in ["target-a", "target-b", "target-c"] {
        fixture.add_target(target);
    }
    let active = fixture.readonly("case-a");
    let service = StructureRunQueryService::new();
    let mut one = fixture::request(1);
    one.page_bytes = MAX_RUN_PAGE_BYTES;
    let page = service
        .list_targets(&active, &one, transport::structure_runs::target_sizing())
        .unwrap();
    let budget = transport::structure_runs::targets_response(Ok(page)).len() as u32;
    let mut request = fixture::request(3);
    request.page_bytes = budget;
    let mut targets = Vec::new();
    loop {
        let page = service
            .list_targets(
                &active,
                &request,
                transport::structure_runs::target_sizing(),
            )
            .unwrap();
        assert!(!page.entries.is_empty());
        let cursor = page.next_cursor.clone();
        targets.extend(
            page.entries
                .iter()
                .map(|entry| entry.result.target_id.clone()),
        );
        assert!(transport::structure_runs::targets_response(Ok(page)).len() <= budget as usize);
        let Some(cursor) = cursor else { break };
        request.cursor = Some(cursor);
    }
    assert_eq!(targets, ["target-a", "target-b", "target-c"]);
}
