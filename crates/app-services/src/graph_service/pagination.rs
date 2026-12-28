use std::{
    cmp::Ordering,
    collections::{BinaryHeap, VecDeque},
    path::Path,
};

use domain::{graph::GraphNode, graph_query::ListGraphNodesRequest, DataSourceId};
use persistence_source::repositories::GraphNodePageCursor;
use persistence_source::repositories::GraphRepo;
use persistence_source::SourceReadAccess;
use persistence_sqlite::CaseReadAccess;

use crate::query_sources::QuerySources;

use super::{source_aggregation::scope_graph_node, GraphServiceError};

const GRAPH_NODE_MERGE_BATCH_SIZE: u32 = 128;

pub fn list_graph_nodes_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    request: ListGraphNodesRequest,
) -> Result<Vec<GraphNode>, GraphServiceError> {
    let case = domain::CaseId(case_id.to_string());
    let mut sources = QuerySources::new(case_conn, case_root, &case)?;
    let page = merge_graph_node_page(&mut sources, case_id, request)?;
    sources.require_current()?;
    Ok(page)
}

pub fn list_graph_nodes(
    conn: &(impl SourceReadAccess + ?Sized),
    case_id: &str,
    request: ListGraphNodesRequest,
) -> Result<Vec<GraphNode>, GraphServiceError> {
    let nodes = GraphRepo::new(conn)
        .list_nodes_for_case(case_id, request.limit.clamp(1, 500), request.offset)
        .map_err(|error| GraphServiceError::Other(format!("graph node list query: {error}")))?;
    Ok(nodes)
}

struct GraphNodeSourceCursor {
    data_source_id: DataSourceId,
    after: Option<GraphNodePageCursor>,
    buffered: VecDeque<GraphNode>,
    exhausted: bool,
}

impl GraphNodeSourceCursor {
    fn new(data_source_id: DataSourceId) -> Self {
        Self {
            data_source_id,
            after: None,
            buffered: VecDeque::new(),
            exhausted: false,
        }
    }

    fn next_node(
        &mut self,
        sources: &mut QuerySources<'_>,
        case_id: &str,
        batch_size: u32,
    ) -> Result<Option<GraphNode>, GraphServiceError> {
        if self.buffered.is_empty() && !self.exhausted {
            self.refill(sources, case_id, batch_size)?;
        }
        Ok(self
            .buffered
            .pop_front()
            .map(|node| scope_graph_node(node, &self.data_source_id)))
    }

    fn refill(
        &mut self,
        sources: &mut QuerySources<'_>,
        case_id: &str,
        batch_size: u32,
    ) -> Result<(), GraphServiceError> {
        let nodes = GraphRepo::new(sources.get(&self.data_source_id.0)?)
            .list_nodes_for_case_after(case_id, batch_size, self.after.as_ref())
            .map_err(|error| {
                GraphServiceError::Other(format!("graph node keyset query: {error}"))
            })?;
        self.exhausted = nodes.len() < batch_size as usize;
        self.after = nodes.last().map(GraphNodePageCursor::from);
        self.buffered = nodes.into();
        Ok(())
    }
}

struct GraphNodeMergeEntry {
    cursor_index: usize,
    node: GraphNode,
}

impl PartialEq for GraphNodeMergeEntry {
    fn eq(&self, other: &Self) -> bool {
        self.cursor_index == other.cursor_index
            && self.node.created_at == other.node.created_at
            && self.node.id == other.node.id
    }
}

impl Eq for GraphNodeMergeEntry {}

impl PartialOrd for GraphNodeMergeEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for GraphNodeMergeEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.node
            .created_at
            .cmp(&other.node.created_at)
            .then_with(|| other.node.id.cmp(&self.node.id))
            .then_with(|| other.cursor_index.cmp(&self.cursor_index))
    }
}

fn merge_graph_node_page(
    sources: &mut QuerySources<'_>,
    case_id: &str,
    request: ListGraphNodesRequest,
) -> Result<Vec<GraphNode>, GraphServiceError> {
    let limit = request.limit.clamp(1, 500);
    let page_end = u64::from(request.offset)
        .checked_add(u64::from(limit))
        .ok_or_else(|| GraphServiceError::InvalidInput("graph page range overflow".to_string()))?;
    let batch_size = u32::try_from(page_end.min(u64::from(GRAPH_NODE_MERGE_BATCH_SIZE)))
        .map_err(|_| GraphServiceError::InvalidInput("graph merge batch overflow".to_string()))?;
    let mut cursors = sources
        .ids()
        .into_iter()
        .map(GraphNodeSourceCursor::new)
        .collect::<Vec<_>>();
    let mut heap = seed_heap(sources, &mut cursors, case_id)?;
    drain_page(
        sources,
        &mut cursors,
        &mut heap,
        case_id,
        request.offset,
        page_end,
        batch_size,
    )
}

fn seed_heap(
    sources: &mut QuerySources<'_>,
    cursors: &mut [GraphNodeSourceCursor],
    case_id: &str,
) -> Result<BinaryHeap<GraphNodeMergeEntry>, GraphServiceError> {
    let mut heap = BinaryHeap::with_capacity(cursors.len());
    for (cursor_index, cursor) in cursors.iter_mut().enumerate() {
        if let Some(node) = cursor.next_node(sources, case_id, 1)? {
            heap.push(GraphNodeMergeEntry { cursor_index, node });
        }
    }
    Ok(heap)
}

fn drain_page(
    sources: &mut QuerySources<'_>,
    cursors: &mut [GraphNodeSourceCursor],
    heap: &mut BinaryHeap<GraphNodeMergeEntry>,
    case_id: &str,
    offset: u32,
    page_end: u64,
    batch_size: u32,
) -> Result<Vec<GraphNode>, GraphServiceError> {
    let mut position = 0_u64;
    let mut page = Vec::with_capacity((page_end - u64::from(offset)) as usize);
    while position < page_end {
        let Some(entry) = heap.pop() else {
            break;
        };
        if position >= u64::from(offset) {
            page.push(entry.node);
        }
        position += 1;
        if position < page_end {
            if let Some(node) =
                cursors[entry.cursor_index].next_node(sources, case_id, batch_size)?
            {
                heap.push(GraphNodeMergeEntry {
                    cursor_index: entry.cursor_index,
                    node,
                });
            }
        }
    }
    Ok(page)
}
