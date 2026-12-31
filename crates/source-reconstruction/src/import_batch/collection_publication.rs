use std::sync::atomic::{AtomicBool, Ordering};

use domain::{structure::CollectionMemberVerification, CaseId, DataSourceId};
use evidence_access::datasource_service::ImageCollectionPlan;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use persistence_source::repositories::SourceMetaRepo;
use persistence_source::repositories::COLLECTION_MEMBER_VERIFICATION_KEY;

use super::{ImageBatchPlan, ImportBatchError, Result};

pub fn validate_collection_publication(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    collection: &ImageBatchPlan,
    plan: &ImageCollectionPlan,
    cancel: &AtomicBool,
) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(ImportBatchError::Cancelled);
    }
    plan.validate_snapshot()?;
    conn.read().with_read_snapshot(|transaction| {
        let members = super::member_binding::ready_import_members(
            transaction,
            case_id,
            &collection.import_set_id,
        )?;
        if members.len() != collection.members.len() {
            return Err(ImportBatchError::Incomplete);
        }
        let sources = DataSourceRepo::new(transaction).find_by_case(case_id)?;
        let revisions = SourceRevisionRepo::new(transaction);
        let fingerprint = plan.content_fingerprint();
        for (index, source_id) in members {
            if cancel.load(Ordering::Acquire) {
                return Err(ImportBatchError::Cancelled);
            }
            let member = collection
                .members
                .iter()
                .find(|member| member.member_index == index)
                .ok_or(ImportBatchError::Incomplete)?;
            let source = sources
                .iter()
                .find(|source| source.id.0 == source_id)
                .ok_or(ImportBatchError::Incomplete)?;
            if source.kind != member.source_kind
                || source.source_path.canonicalize()? != member.source_path.canonicalize()?
            {
                return Err(ImportBatchError::Incomplete);
            }
            let (reference, content) = revisions.current(&case_id.0, &source_id)?;
            revisions.require_current(&reference)?;
            let expected = plan.source_content(&member.source_path, &member.source_kind)?;
            if content.logical_size != expected.logical_size
                || content.metadata_identity.as_deref()
                    != Some(expected.metadata_identity().as_str())
            {
                return Err(ImportBatchError::Incomplete);
            }
            let source_conn = persistence_source::control::open_registered_source_db_read_only(
                transaction,
                case_root,
                &DataSourceId(source_id),
            )?;
            let json = SourceMetaRepo::new(&source_conn)
                .read(COLLECTION_MEMBER_VERIFICATION_KEY)?
                .ok_or(ImportBatchError::Incomplete)?;
            let verified: CollectionMemberVerification = serde_json::from_str(&json)?;
            if verified.source != reference || verified.collection_fingerprint != fingerprint {
                return Err(ImportBatchError::Incomplete);
            }
        }
        plan.validate_snapshot()?;
        Ok(())
    })
}
