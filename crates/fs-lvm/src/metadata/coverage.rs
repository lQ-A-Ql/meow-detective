use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{SegmentArea, VolumeGroup};

impl VolumeGroup {
    /// Transitive physical dependencies, including thin metadata and internal LVs.
    /// A missing entry means the layout cannot be resolved from this metadata.
    pub fn volume_requirements(&self) -> BTreeMap<&str, BTreeSet<&str>> {
        let mut pending = BTreeMap::new();
        let mut dependents = BTreeMap::<_, Vec<_>>::new();
        let mut ready = VecDeque::new();
        for lv in &self.logical_volumes {
            let name = lv.name.as_str();
            let mut physical = BTreeSet::new();
            let mut logical = BTreeSet::new();
            let mut assigned = true;
            for segment in &lv.segments {
                logical.extend(segment.dependencies.referenced_lvs());
                for area in &segment.areas {
                    match area {
                        SegmentArea::PhysicalVolume { name, .. } => {
                            physical.insert(name.as_str());
                        }
                        SegmentArea::LogicalVolume { name, .. } => {
                            logical.insert(name.as_str());
                        }
                        SegmentArea::Unassigned { .. } => {
                            assigned = false;
                        }
                    }
                }
            }
            if !assigned {
                continue;
            }
            if logical.is_empty() && !physical.is_empty() {
                ready.push_back(name);
            }
            pending.insert(name, (logical.len(), physical));
            for dependency in logical {
                dependents.entry(dependency).or_default().push(name);
            }
        }
        let mut requirements = BTreeMap::new();
        while let Some(name) = ready.pop_front() {
            let (_, physical) = pending.remove(name).expect("ready volume");
            for parent in dependents.remove(name).unwrap_or_default() {
                let (remaining, inputs) = pending.get_mut(parent).expect("dependent volume");
                inputs.extend(physical.iter().copied());
                *remaining -= 1;
                if *remaining == 0 {
                    ready.push_back(parent);
                }
            }
            requirements.insert(name, physical);
        }
        requirements
    }

    pub fn available_volumes(&self, available: &BTreeSet<&str>) -> BTreeSet<String> {
        self.volume_requirements()
            .into_iter()
            .filter(|(_, required)| required.is_subset(available))
            .map(|(name, _)| name.to_owned())
            .collect()
    }
}
