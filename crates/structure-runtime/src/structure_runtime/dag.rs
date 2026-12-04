use std::collections::{BTreeMap, BTreeSet};

use petgraph::{
    acyclic::Acyclic,
    data::Build,
    stable_graph::{NodeIndex, StableDiGraph},
};

use super::{ActivityDefinition, RuntimeError};

#[derive(Clone)]
pub struct ActivityDag {
    limit: usize,
    edge_limit: usize,
    definitions: BTreeMap<String, ActivityDefinition>,
    graph: Acyclic<StableDiGraph<String, ()>>,
    indices: BTreeMap<String, NodeIndex>,
    completed_dependencies: BTreeSet<String>,
}

impl ActivityDag {
    pub fn new(limit: usize, edge_limit: usize) -> Result<Self, RuntimeError> {
        if limit == 0 || edge_limit == 0 {
            return Err(RuntimeError::Capacity);
        }
        Ok(Self {
            limit,
            edge_limit,
            definitions: BTreeMap::new(),
            graph: Acyclic::new(),
            indices: BTreeMap::new(),
            completed_dependencies: BTreeSet::new(),
        })
    }

    pub fn insert_batch(
        &mut self,
        activities: Vec<ActivityDefinition>,
    ) -> Result<BTreeSet<String>, RuntimeError> {
        self.insert_with_completed(activities, &BTreeSet::new())
    }

    pub(in crate::structure_runtime) fn insert_with_completed(
        &mut self,
        activities: Vec<ActivityDefinition>,
        completed: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>, RuntimeError> {
        let mut additions = BTreeMap::new();
        for activity in activities {
            let key = activity.key()?;
            if let Some(existing) = self.definitions.get(&key).or_else(|| additions.get(&key)) {
                if existing != &activity {
                    return Err(RuntimeError::ConflictingWork);
                }
            } else {
                if self.definitions.len() + additions.len() >= self.limit {
                    return Err(RuntimeError::Capacity);
                }
                additions.insert(key, activity);
            }
        }
        if additions.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut edge_count = self.edge_count();
        for definition in additions.values() {
            edge_count = edge_count
                .checked_add(definition.dependencies.len())
                .filter(|count| *count <= self.edge_limit)
                .ok_or(RuntimeError::Capacity)?;
            if definition.dependencies.iter().any(|dependency| {
                !self.has_dependency(dependency)
                    && !completed.contains(dependency)
                    && !additions.contains_key(dependency)
            }) {
                return Err(RuntimeError::MissingDependency);
            }
        }
        let mut graph = self.graph.clone();
        let mut indices = self.indices.clone();
        for key in additions.keys() {
            indices.insert(key.clone(), graph.add_node(key.clone()));
        }
        for (key, definition) in &additions {
            for dependency in &definition.dependencies {
                if let Some(parent) = indices.get(dependency) {
                    graph
                        .try_add_edge(*parent, indices[key], ())
                        .map_err(|_| RuntimeError::DependencyCycle)?;
                }
            }
        }
        let inserted = additions.keys().cloned().collect();
        self.graph = graph;
        self.indices = indices;
        self.definitions.extend(additions);
        self.completed_dependencies
            .extend(completed.iter().cloned());
        Ok(inserted)
    }

    pub fn get(&self, key: &str) -> Option<&ActivityDefinition> {
        self.definitions.get(key)
    }

    pub(in crate::structure_runtime) fn has_dependency(&self, key: &str) -> bool {
        self.indices.contains_key(key) || self.completed_dependencies.contains(key)
    }

    pub fn definitions(&self) -> impl Iterator<Item = (&String, &ActivityDefinition)> {
        self.definitions.iter()
    }

    pub fn node_count(&self) -> usize {
        self.graph.inner().node_count()
    }

    pub fn edge_count(&self) -> usize {
        self.graph.inner().edge_count()
    }

    pub(in crate::structure_runtime) fn retire_completed(
        &mut self,
        keys: &BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        self.completed_dependencies.extend(keys.iter().cloned());
        for key in keys {
            let index = self
                .indices
                .remove(key)
                .ok_or(RuntimeError::InvalidDefinition)?;
            self.graph.remove_node(index);
            self.definitions.remove(key);
        }
        let needed = self
            .definitions
            .values()
            .flat_map(|definition| definition.dependencies.iter().cloned())
            .collect::<BTreeSet<_>>();
        self.completed_dependencies
            .retain(|key| needed.contains(key));
        Ok(())
    }
}
