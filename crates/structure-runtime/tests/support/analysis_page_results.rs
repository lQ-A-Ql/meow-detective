use std::path::Path;

use domain::structure::{ActivityState, RunOwner};
use persistence_source::analysis_results::{
    read_analysis_result, AnalysisResult, AnalysisResultRef,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;

pub fn read(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    owner: &RunOwner,
    profile: &str,
) -> Vec<AnalysisResult> {
    let repository = StructureRunRepo::new(connection);
    let mut cursor = None;
    let mut results = Vec::new();
    loop {
        let page = repository
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 1,
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        for entry in page.entries {
            if entry.registration.definition["work"]["adapterId"] != profile {
                continue;
            }
            let activity = entry.registration.activity;
            assert_eq!(
                activity.state,
                ActivityState::Succeeded,
                "profile={profile}, operation={}, guest_page={}, {activity:?}",
                entry.registration.definition["work"]["operationId"],
                entry.registration.definition["parameters"]["guestPage"]["ordinal"]
            );
            let id = activity.output_receipt.unwrap();
            let checkpoint = repository
                .get_checkpoint(&owner.key, &owner.attempt_id, &activity.work_key, &id)
                .unwrap()
                .unwrap();
            let reference: AnalysisResultRef =
                serde_json::from_value(checkpoint.payload["reference"].clone()).unwrap();
            let receipt = persistence_sqlite::repositories::StructureReceiptRepo::new(connection)
                .get_for_run(owner, &id)
                .unwrap()
                .unwrap();
            let result = read_analysis_result(root, receipt.source_revision(), &id).unwrap();
            assert_eq!(result.reference, reference);
            assert_eq!(result.receipt.id, id);
            results.push(result);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return results;
        }
    }
}
