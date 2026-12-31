use super::{DbError, DbResult, SourceRevisionRef, SourceRevisionRepo};
use domain::structure::{DigestVerification, ResourceKind, SourceCaptureRef, StorageRoot};
use std::collections::{BTreeMap, VecDeque};

const MAX_NODES: usize = 1024;
pub(super) const MAX_EDGES: usize = 4096;
const MAX_DEPTH: usize = 64;

type Graph = BTreeMap<String, Vec<SourceRevisionRef>>;

impl<M: crate::CaseAccessMode> SourceRevisionRepo<'_, M> {
    pub(crate) fn require_child_depth(&self, source: &SourceRevisionRef) -> DbResult<()> {
        self.require_current_revision(source)?;
        let (_, depth) = validated_graph(self, &source.case_id, &source.source_id, None, false)?;
        if depth >= MAX_DEPTH {
            return Err(limit_error(
                ResourceKind::DependencyDepth,
                depth + 1,
                MAX_DEPTH,
            ));
        }
        Ok(())
    }

    pub fn storage_roots(&self, reference: &SourceRevisionRef) -> DbResult<Vec<StorageRoot>> {
        self.read_snapshot(|| {
            self.require_current_revision(reference)?;
            let (graph, _) =
                validated_graph(self, &reference.case_id, &reference.source_id, None, false)?;
            graph
                .iter()
                .filter(|(_, parents)| parents.is_empty())
                .map(|(id, _)| {
                    let (source, content) = self.current(&reference.case_id, id)?;
                    Ok(StorageRoot {
                        capture: SourceCaptureRef {
                            source,
                            acquisition_id: content.acquisition_id,
                        },
                        verified_container_sha256: content
                            .container_sha256
                            .filter(|_| {
                                content.container_sha256_status == DigestVerification::Verified
                            })
                            .map(|digest| digest.to_ascii_lowercase()),
                    })
                })
                .collect()
        })
    }
}

pub(super) fn validate<M: crate::CaseAccessMode>(
    repo: &SourceRevisionRepo<'_, M>,
    case_id: &str,
    root: &str,
    proposed_inputs: Option<&[SourceRevisionRef]>,
    require_inputs: bool,
) -> DbResult<()> {
    validated_graph(repo, case_id, root, proposed_inputs, require_inputs).map(|_| ())
}

pub(super) fn snapshot<M: crate::CaseAccessMode>(
    repo: &SourceRevisionRepo<'_, M>,
    reference: &SourceRevisionRef,
) -> DbResult<Vec<SourceRevisionRef>> {
    repo.require_current_revision(reference)?;
    let (graph, _) = validated_graph(repo, &reference.case_id, &reference.source_id, None, false)?;
    let mut revisions = graph.into_values().flatten().collect::<Vec<_>>();
    revisions.push(reference.clone());
    revisions.sort_unstable_by(|a, b| a.source_id.cmp(&b.source_id));
    revisions.dedup();
    Ok(revisions)
}

fn validated_graph<M: crate::CaseAccessMode>(
    repo: &SourceRevisionRepo<'_, M>,
    case_id: &str,
    root: &str,
    proposed_inputs: Option<&[SourceRevisionRef]>,
    require_inputs: bool,
) -> DbResult<(Graph, usize)> {
    let mut graph = Graph::new();
    let mut pending = VecDeque::from([root.to_owned()]);
    let mut edges = 0usize;
    while let Some(source) = pending.pop_front() {
        if graph.contains_key(&source) {
            continue;
        }
        if graph.len() >= MAX_NODES {
            return Err(limit_error(
                ResourceKind::MappingNodes,
                graph.len() + 1,
                MAX_NODES,
            ));
        }
        let inputs = match proposed_inputs.filter(|_| source == root) {
            Some(inputs) => inputs.to_vec(),
            None => bounded_inputs(repo, case_id, &source, MAX_EDGES - edges)?,
        };
        if source == root && require_inputs && inputs.is_empty() {
            return Err(DbError::System("structure view inputs are missing".into()));
        }
        edges += inputs.len();
        if edges > MAX_EDGES {
            return Err(limit_error(ResourceKind::DependencyEdges, edges, MAX_EDGES));
        }
        for input in &inputs {
            if input.case_id != case_id {
                return Err(DbError::System("structure dependency case mismatch".into()));
            }
            repo.require_current_revision(input)?;
            pending.push_back(input.source_id.clone());
        }
        graph.insert(source, inputs);
    }
    let depth = validate_topology(&graph, root)?;
    Ok((graph, depth))
}

fn bounded_inputs<M: crate::CaseAccessMode>(
    repo: &SourceRevisionRepo<'_, M>,
    case_id: &str,
    source: &str,
    remaining: usize,
) -> DbResult<Vec<SourceRevisionRef>> {
    let mut statement = repo.conn.prepare_cached(
        "SELECT parent_source_id, parent_revision FROM structure_view_inputs
         WHERE derived_source_id = ?1 ORDER BY input_ordinal LIMIT ?2",
    )?;
    let records = statement
        .query_map(rusqlite::params![source, remaining + 1], |row| {
            Ok(SourceRevisionRef {
                case_id: case_id.into(),
                source_id: row.get(0)?,
                revision: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if records.len() > remaining {
        return Err(limit_error(
            ResourceKind::DependencyEdges,
            MAX_EDGES + 1,
            MAX_EDGES,
        ));
    }
    Ok(records)
}

fn validate_topology(graph: &Graph, root: &str) -> DbResult<usize> {
    let mut incoming = graph
        .keys()
        .map(|id| (id.as_str(), 0usize))
        .collect::<BTreeMap<_, _>>();
    for parents in graph.values() {
        for parent in parents {
            *incoming
                .get_mut(parent.source_id.as_str())
                .expect("validated dependency node") += 1;
        }
    }
    let mut pending = VecDeque::from([root]);
    let mut depths = BTreeMap::from([(root, 0usize)]);
    let mut visited = 0usize;
    while let Some(source) = pending.pop_front() {
        if incoming[source] != 0 {
            return Err(cycle_error());
        }
        visited += 1;
        let next_depth = depths[source] + 1;
        for parent in &graph[source] {
            if next_depth > MAX_DEPTH {
                return Err(limit_error(
                    ResourceKind::DependencyDepth,
                    next_depth,
                    MAX_DEPTH,
                ));
            }
            let parent = parent.source_id.as_str();
            let depth = depths.entry(parent).or_default();
            *depth = (*depth).max(next_depth);
            let remaining = incoming.get_mut(parent).expect("validated dependency node");
            *remaining -= 1;
            if *remaining == 0 {
                pending.push_back(parent);
            }
        }
    }
    if visited != graph.len() {
        return Err(cycle_error());
    }
    Ok(depths.into_values().max().unwrap_or(0))
}

fn cycle_error() -> DbError {
    DbError::System("structure view dependency cycle".into())
}

fn limit_error(resource: ResourceKind, required: usize, limit: usize) -> DbError {
    DbError::SourceDependencyLimit {
        resource,
        required: required as u64,
        limit: limit as u64,
    }
}
