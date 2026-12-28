use domain::EdgeType;
use persistence_sqlite::{repositories::GraphNeighborQuery, DbResult};

use super::{Direction, GraphNeighborPage, GraphRepo};

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    pub fn get_neighbors_bounded(
        &self,
        node_id: &str,
        edge_types: &[EdgeType],
        direction: Direction,
        confidence_floor: Option<f64>,
        limit: u32,
    ) -> DbResult<GraphNeighborPage> {
        self.conn
            .graph_neighbors(node_id, edge_types, direction, confidence_floor, limit)
    }
}
