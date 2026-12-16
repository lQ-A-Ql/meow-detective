use persistence_sqlite::repositories::relationship_candidates;
use persistence_sqlite::repositories::RelationshipPattern;
use persistence_sqlite::CaseReadAccess;

use crate::entity_resolution::EntityResolutionError;

pub(super) type RelationshipRow = persistence_sqlite::repositories::RelationshipCandidate;

pub(super) fn communicates_with(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::CommunicatesWith,
    )?)
}

pub(super) fn ownership(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::Owns,
    )?)
}

pub(super) fn logged_into(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::LoggedInto,
    )?)
}

pub(super) fn executed(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::Executed,
    )?)
}
