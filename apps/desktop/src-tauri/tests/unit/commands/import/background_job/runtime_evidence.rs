use std::{collections::BTreeMap, path::Path};

use domain::{
    structure::{ActivityState, RunOwner},
    CaseId, DataSourceId, DataSourceKind, DataSourcePlatform,
};
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, AnalysisResult, AnalysisResultRef, AnalysisResultScope,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::RunCheckpoint;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Checkpoint {
    reference: AnalysisResultRef,
    scope: AnalysisResultScope,
}

pub(super) fn processing(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    owner: &RunOwner,
    source: &DataSourceId,
) -> BTreeMap<String, serde_json::Value> {
    let runs = StructureRunRepo::new(connection);
    let mut cursor = None;
    let mut outputs = BTreeMap::new();
    loop {
        let page = runs
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    cursor,
                    limit: 128,
                    max_bytes: 4 * 1024 * 1024,
                },
            )
            .expect("query actual import activities");
        for row in page.entries {
            if row.registration.definition["work"]["adapterId"] != "native-processing" {
                continue;
            }
            let activity = row.registration.activity;
            let Some(receipt_id) = activity.output_receipt else {
                continue;
            };
            let checkpoint = runs
                .get_checkpoint(
                    &owner.key,
                    &owner.attempt_id,
                    &activity.work_key,
                    &receipt_id,
                )
                .expect("query exact processing output checkpoint")
                .expect("saved processing checkpoint");
            assert_eq!(checkpoint.payload["analysisProfile"], "native-processing");
            let saved = snapshot(connection, root, owner, checkpoint);
            let receipt = saved.receipt;
            if receipt.source_revision.source_id != source.0 {
                continue;
            }
            assert_eq!(activity.state, ActivityState::Succeeded);
            assert_eq!(receipt.source_revision.case_id, owner.key.case_id);
            let output = saved.output;
            assert_eq!(
                output["sourceRevision"],
                serde_json::to_value(&receipt.source_revision).unwrap()
            );
            let kind = output["kind"]
                .as_str()
                .expect("native processing kind")
                .to_owned();
            assert_eq!(
                row.registration.definition["work"]["operationId"],
                format!("process-{kind}")
            );
            assert!(outputs.insert(kind, output).is_none());
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    outputs
}

fn snapshot(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    owner: &RunOwner,
    checkpoint: RunCheckpoint,
) -> AnalysisResult {
    let receipt = StructureReceiptRepo::new(connection)
        .get_for_run(owner, &checkpoint.checkpoint_id)
        .expect("query actual output receipt")
        .expect("saved output receipt");
    let StoredStructureReceipt::Snapshot(receipt) = receipt else {
        panic!("native output must retain its Snapshot receipt");
    };
    let checkpoint: Checkpoint =
        serde_json::from_value(checkpoint.payload).expect("native checkpoint schema");
    let saved = read_analysis_result_with_scope(
        root,
        &receipt.source_revision,
        &receipt.id,
        checkpoint.scope,
    )
    .expect("read actual native Snapshot body");
    assert_eq!(saved.reference, checkpoint.reference);
    assert_eq!(saved.receipt, receipt);
    saved
}

pub(super) fn ceph_scope(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    owner: &RunOwner,
) -> String {
    let runs = StructureRunRepo::new(connection);
    let mut scopes = std::collections::BTreeSet::new();
    let mut cursor = None;
    loop {
        let page = runs
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    cursor,
                    limit: 128,
                    max_bytes: 4 * 1024 * 1024,
                },
            )
            .expect("query actual Ceph activities");
        for row in page.entries {
            let activity = row.registration.activity;
            let Some(receipt_id) = activity.output_receipt else {
                continue;
            };
            if row.registration.definition["work"]["adapterId"] != "native-ceph-collection" {
                continue;
            }
            let checkpoint = runs
                .get_checkpoint(
                    &owner.key,
                    &owner.attempt_id,
                    &activity.work_key,
                    &receipt_id,
                )
                .expect("query exact Ceph output checkpoint")
                .expect("saved Ceph output checkpoint");
            if checkpoint.payload["nativeKind"] != "ceph" {
                continue;
            }
            assert_eq!(activity.state, ActivityState::Succeeded);
            let output: structure_runtime::structure_runtime::NativeCephResult =
                serde_json::from_value(snapshot(connection, root, owner, checkpoint).output)
                    .expect("typed native Ceph output");
            if let structure_runtime::structure_runtime::NativeCephResult::Discovery(discovery) =
                output
            {
                if discovery.inputs.len() == super::PVE_RBD_REPLICA_COUNT
                    && discovery.rbd.iter().any(|plan| {
                        plan.image_id == super::PVE_RBD_IMAGE_ID && plan.coverage.is_complete()
                    })
                {
                    scopes.insert(discovery.ceph_scope_id);
                }
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        scopes.len(),
        1,
        "one complete three-replica PVE RBD discovery scope"
    );
    scopes.pop_first().unwrap()
}

pub(super) fn assert_linux_processing(outputs: &BTreeMap<String, serde_json::Value>) {
    assert_eq!(
        outputs.keys().map(String::as_str).collect::<Vec<_>>(),
        ["artifacts", "graph", "platform", "search", "timeline"]
    );
    assert!(outputs.values().all(|body| body["platform"] == "linux"));
}

pub(super) fn registered_inputs(
    connection: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
) -> Vec<import_core::pipeline::ImportSourceConfig> {
    let sources = DataSourceRepo::new(connection);
    let configs = sources
        .find_by_case(case)
        .expect("query registered physical import inputs")
        .into_iter()
        .filter(|source| matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01))
        .map(|source| {
            let storage = sources
                .find_storage(&source.id)
                .expect("query registered input settings")
                .expect("registered input storage");
            let platform = DataSourcePlatform::from_storage_str(Some(&storage.platform))
                .expect("registered input platform");
            import_core::pipeline::ImportSourceConfig::from_registered(
                &source,
                platform,
                storage.profile,
            )
            .expect("prepare registered physical import input")
        })
        .collect::<Vec<_>>();
    assert!(
        !configs.is_empty(),
        "retained case requires physical inputs"
    );
    configs
}
