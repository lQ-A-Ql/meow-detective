use domain::CaseId;
use persistence_sqlite::repositories::LinuxTopologyMembershipRecord;
use persistence_sqlite::repositories::LinuxTopologyMembershipRepo;
use persistence_sqlite::repositories::LinuxTopologyScopeRecord;
use persistence_sqlite::repositories::LinuxTopologyScopeRepo;

use super::super::{ActivityDefinition, ExecutionContext, RuntimeError};
use super::NativeRbdPlan;

pub(super) fn register(
    connection: &mut persistence_sqlite::CaseWriteSession,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    plan: &NativeRbdPlan,
) -> Result<(), RuntimeError> {
    connection.with_immediate_tx(|transaction| -> Result<(), RuntimeError> {
        context.require_running_activity(transaction, activity)?;
        for parent in &plan.inputs {
            super::evidence::require_capture(transaction, &parent.capture)?;
        }
        let case_id = CaseId(context.request.case_id.clone());
        let scopes = LinuxTopologyScopeRepo::new(transaction);
        let memberships = LinuxTopologyMembershipRepo::new(transaction);
        let expected = plan
            .inputs
            .iter()
            .map(|input| input.capture.source.source_id.clone())
            .collect::<Vec<_>>();
        if let Some(existing) = scopes.find_summary(&case_id.0, &plan.ceph_scope_id)? {
            if existing.status != "ready"
                || scopes.find_kind(&plan.ceph_scope_id)?.as_deref() != Some("ceph")
                || memberships.find_source_ids(&plan.ceph_scope_id)? != expected
            {
                return Err(RuntimeError::InvalidOutput);
            }
        } else {
            scopes.insert(&LinuxTopologyScopeRecord {
                id: plan.ceph_scope_id.clone(),
                case_id: case_id.0,
                scope_kind: "ceph".into(),
                name: "Ceph storage evidence".into(),
                identity_state: "proven".into(),
                identity_fingerprint: Some(domain::structure::canonical_identity_digest(
                    "native-ceph-scope-inputs-v1",
                    &plan.inputs,
                )?),
                status: "ready".into(),
                evidence_completeness: "complete".into(),
                diagnostics_json: serde_json::to_string(&plan.coverage.diagnostics)
                    .map_err(|_| RuntimeError::InvalidOutput)?,
            })?;
            for (index, input) in plan.inputs.iter().enumerate() {
                memberships.insert(&LinuxTopologyMembershipRecord {
                    scope_id: plan.ceph_scope_id.clone(),
                    data_source_id: input.capture.source.source_id.clone(),
                    role: "storage_node".into(),
                    member_index: Some(u32::try_from(index).map_err(|_| RuntimeError::Capacity)?),
                    confidence: "proven".into(),
                    provenance_json: serde_json::to_string(input)
                        .map_err(|_| RuntimeError::InvalidOutput)?,
                })?;
            }
        }
        context.require_running_activity(transaction, activity)?;
        Ok(())
    })
}
