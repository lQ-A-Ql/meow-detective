use domain::analysis_query::CorrelationSnapshot;
use serde_json::Value;

use crate::{proto::meow::correlation::v1 as wire, CommandError};

mod projection;

pub const PAGE_DEFAULT: u32 = 50;
pub const PAGE_MAX: u32 = 100;

pub fn request(arguments: &Value) -> Result<(u64, u32), CommandError> {
    let request: wire::CorrelationSnapshotRequest = crate::proto_json::from_value(
        "meow.correlation.v1.CorrelationSnapshotRequest",
        arguments.clone(),
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    let offset = request.offset.unwrap_or(0);
    let limit = request.limit.unwrap_or(PAGE_DEFAULT);
    if !(1..=PAGE_MAX).contains(&limit) {
        return Err(CommandError::invalid_input(format!(
            "limit must be between 1 and {PAGE_MAX}"
        )));
    }
    offset
        .checked_add(u64::from(limit))
        .ok_or_else(|| CommandError::invalid_input("correlation page range overflows"))?;
    Ok((offset, limit))
}

pub fn page(
    snapshot: CorrelationSnapshot,
    offset: u64,
    limit: u32,
) -> Result<wire::CorrelationSnapshotPage, CommandError> {
    if !(1..=PAGE_MAX).contains(&limit) {
        return Err(CommandError::invalid_input(
            "correlation page limit is invalid",
        ));
    }
    let end = offset
        .checked_add(u64::from(limit))
        .ok_or_else(|| CommandError::invalid_input("correlation page range overflows"))?;
    let has_more = [
        snapshot.node_count,
        snapshot.edge_count,
        snapshot.cluster_count,
        snapshot.lead_count,
    ]
    .into_iter()
    .any(|count| u64::from(count) > end);
    let start = usize::try_from(offset)
        .map_err(|_| CommandError::invalid_input("correlation page range is unsupported"))?;
    Ok(wire::CorrelationSnapshotPage {
        generated_at: snapshot.generated_at,
        node_count: snapshot.node_count,
        edge_count: snapshot.edge_count,
        cluster_count: snapshot.cluster_count,
        lead_count: snapshot.lead_count,
        family_coverage: snapshot
            .family_coverage
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, _>>()?,
        offset,
        limit,
        has_more,
        next_offset: has_more.then_some(end),
        nodes: snapshot
            .nodes
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .map(projection::node)
            .collect::<Result<_, _>>()?,
        edges: snapshot
            .edges
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .map(projection::edge)
            .collect(),
        clusters: snapshot
            .clusters
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .map(projection::cluster)
            .collect(),
        leads: snapshot
            .leads
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .map(projection::lead)
            .collect::<Result<_, _>>()?,
    })
}

pub fn request_schema() -> Value {
    let mut generated = crate::mcp_files::schema(include_str!(
        "../schema/meow/correlation/v1/correlation.CorrelationSnapshotRequest.schema.json"
    ));
    generated["properties"]["offset"]["default"] = "0".into();
    generated["properties"]["limit"]["default"] = PAGE_DEFAULT.into();
    generated["properties"]["limit"]["minimum"] = 1.into();
    generated["properties"]["limit"]["maximum"] = PAGE_MAX.into();
    generated
}

pub fn page_schema() -> Value {
    crate::mcp_files::schema(include_str!(
        "../schema/meow/correlation/v1/correlation.CorrelationSnapshotPage.schema.json"
    ))
}
