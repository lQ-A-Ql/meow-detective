mod spaces;

use super::primitives;
use crate::proto::meow::structure::coverage::{
    bytes::v1 as bytes, namespace::v1 as namespace, v1 as wire,
};
use domain::structure as model;

pub fn output(value: &model::TargetCoverage) -> wire::TargetCoverage {
    use wire::target_coverage::Coverage;
    wire::TargetCoverage {
        coverage: Some(match value {
            model::TargetCoverage::Unresolved(value) => {
                Coverage::Unresolved(super::selectors::output(value))
            }
            model::TargetCoverage::Bytes(value) => Coverage::Bytes(bytes::ByteCoverage {
                target_size: value.target_size,
                requested: value.requested.iter().map(primitives::range).collect(),
                verified: value.verified.iter().map(primitives::range).collect(),
                native_holes: value.native_holes.iter().map(primitives::range).collect(),
                unknown: value.unknown.iter().map(primitives::range).collect(),
                unreadable: value.unreadable.iter().map(primitives::range).collect(),
            }),
            model::TargetCoverage::Namespace(value) => Coverage::Namespace(namespace_output(value)),
            model::TargetCoverage::Keys(value) => Coverage::Keys(spaces::keys(value)),
            model::TargetCoverage::Events(value) => Coverage::Events(spaces::events(value)),
            model::TargetCoverage::Runtime(value) => Coverage::Runtime(spaces::runtime(value)),
        }),
    }
}

fn namespace_output(value: &model::NamespaceCoverage) -> namespace::NamespaceCoverage {
    namespace::NamespaceCoverage {
        context: Some(spaces::context(&value.context)),
        root_id: value.root_id.clone(),
        query_sha256: value.query_sha256.clone(),
        ordering_id: value.ordering_id.clone(),
        pages: value
            .pages
            .iter()
            .map(|value| namespace::NamespacePage {
                input_cursor: value.input_cursor.clone(),
                first_ordinal: value.first_ordinal,
                object_count: value.object_count,
                page_sha256: value.page_sha256.clone(),
                verified: value.verified,
                end: Some(match &value.end {
                    model::NamespacePageEnd::More { cursor } => {
                        namespace::namespace_page::End::MoreCursor(cursor.clone())
                    }
                    model::NamespacePageEnd::Eof { witness_sha256 } => {
                        namespace::namespace_page::End::EofWitnessSha256(witness_sha256.clone())
                    }
                }),
            })
            .collect(),
        manifest: value
            .manifest
            .as_ref()
            .map(|value| namespace::NamespaceManifest {
                page_count: value.page_count,
                verified_objects: value.verified_objects,
                last_page_sha256: value.last_page_sha256.clone(),
                last_receipt_id: value.last_receipt_id.clone(),
                eof_witness_sha256: value.eof_witness_sha256.clone(),
                manifest_sha256: value.manifest_sha256.clone(),
            }),
    }
}
