use std::collections::BTreeSet;
use std::path::PathBuf;

use evidence_access::source_runtime::SourceSnapshot;

#[derive(Clone, PartialEq, Eq)]
pub enum ImportInputs {
    Exclusive,
    Independent {
        source_id: String,
        paths: BTreeSet<PathBuf>,
        identities: BTreeSet<Vec<u8>>,
    },
}

impl ImportInputs {
    pub fn for_image(source_id: String, snapshot: &SourceSnapshot) -> Self {
        if snapshot.is_empty() || snapshot.member_identities().any(<[u8]>::is_empty) {
            return Self::Exclusive;
        }
        Self::Independent {
            source_id,
            paths: snapshot.paths().map(PathBuf::from).collect(),
            identities: snapshot.member_identities().map(<[u8]>::to_vec).collect(),
        }
    }

    pub(super) fn conflicts(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Independent {
                    source_id,
                    paths,
                    identities,
                },
                Self::Independent {
                    source_id: id,
                    paths: other_paths,
                    identities: other_ids,
                },
            ) => {
                source_id == id
                    || !identities.is_disjoint(other_ids)
                    || paths.iter().any(|path| {
                        other_paths
                            .iter()
                            .any(|other| path.starts_with(other) || other.starts_with(path))
                    })
            }
            _ => true,
        }
    }
}
