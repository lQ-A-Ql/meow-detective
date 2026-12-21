use std::path::Path;

use domain::{CaseId, GraphNode};
use persistence_source::repositories as graph_repo;
use persistence_sqlite::repositories::GraphRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_db;

use super::{case_graph::open_case_graph_if_current, GraphServiceError};

pub fn get_graph_node_for_case_read_only(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    node_id: &str,
) -> Result<Option<GraphNode>, GraphServiceError> {
    if node_id.starts_with("case:entity:") {
        let overlay =
            open_case_graph_if_current(case_conn, case_root, case_id)?.ok_or_else(|| {
                GraphServiceError::NotFound("current case graph projection is unavailable".into())
            })?;
        let result = validate_case_node(
            GraphRepo::new(&overlay.connection).get_node(node_id)?,
            case_id,
        )?;
        overlay.validate_publication(case_conn, case_root, case_id)?;
        return Ok(result);
    }
    let (source_id, local_id) =
        persistence_source::control::parse_source_scoped_id("Graph node id", node_id)
            .map_err(|error| GraphServiceError::InvalidInput(error.to_string()))?;
    let source = source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        &CaseId(case_id.into()),
        &source_id,
    )?;
    let native = persistence_source::runtime::open_source_for_read(&source.connection)?;
    native.require_projection_complete(&native.snapshot(), &source_id.0)?;
    Ok(validate_case_node(
        graph_repo::GraphRepo::new(&source.connection).get_node(&local_id)?,
        case_id,
    )?
    .map(|mut node| {
        node.id = persistence_source::control::encode_source_scoped_id(&source_id, &node.id);
        node
    }))
}

fn validate_case_node(
    node: Option<GraphNode>,
    case_id: &str,
) -> Result<Option<GraphNode>, GraphServiceError> {
    if node.as_ref().is_some_and(|node| node.case_id != case_id) {
        return Err(GraphServiceError::InvalidInput(
            "graph node belongs to another case".into(),
        ));
    }
    Ok(node)
}
