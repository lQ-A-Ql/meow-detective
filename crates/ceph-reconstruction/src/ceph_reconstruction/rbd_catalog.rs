use std::collections::HashMap;

use ceph_wire::RbdImageMetadata;
use persistence_source::repositories::CephBluestoreOmapAggregate;
use persistence_source::repositories::CephBluestoreOmapScopeRecord;
use persistence_source::repositories::CephBluestoreRbdHeaderRecord;
use thiserror::Error;

use super::rbd_reader::{RbdReadContext, RBD_FEATURE_OPERATIONS};

#[derive(Debug, Error)]
pub enum RbdCatalogError {
    #[error("RBD OMAP aggregate has no directory mapping for image {image_id}")]
    MissingDirectoryMapping { image_id: String },
    #[error("RBD OMAP header is missing {field} for image {image_id}")]
    MissingField {
        image_id: String,
        field: &'static str,
    },
    #[error("RBD OMAP header field {field} is invalid for image {image_id}")]
    InvalidField {
        image_id: String,
        field: &'static str,
    },
    #[error("RBD OMAP header has no data pool for image {image_id}")]
    MissingDataPool { image_id: String },
    #[error("RBD OMAP header scope is not present for image {image_id}")]
    MissingScope { image_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RbdImageDescriptor {
    pub metadata: RbdImageMetadata,
    pub scope_identity: String,
    pub context: RbdReadContext,
}

pub fn discover_rbd_images(
    aggregate: &CephBluestoreOmapAggregate,
) -> Result<Vec<RbdImageDescriptor>, RbdCatalogError> {
    let mut mappings = HashMap::with_capacity(aggregate.directory_mappings.len());
    for mapping in &aggregate.directory_mappings {
        mappings
            .entry(mapping.image_id.as_str())
            .or_insert(mapping.image_name.as_str());
    }
    let mut scopes = HashMap::with_capacity(aggregate.scopes.len());
    for scope in &aggregate.scopes {
        scopes.entry(scope.scope_identity.as_str()).or_insert(scope);
    }
    aggregate
        .rbd_headers
        .iter()
        .map(|header| {
            let image_name = mappings
                .get(header.image_id.as_str())
                .copied()
                .ok_or_else(|| RbdCatalogError::MissingDirectoryMapping {
                    image_id: header.image_id.clone(),
                })?;
            let scope = scopes
                .get(header.scope_identity.as_str())
                .copied()
                .ok_or_else(|| RbdCatalogError::MissingScope {
                    image_id: header.image_id.clone(),
                })?;
            build_descriptor(header, image_name, scope)
        })
        .collect()
}

pub fn discover_rbd_image(
    aggregate: &CephBluestoreOmapAggregate,
    image_id: &str,
) -> Result<Option<RbdImageDescriptor>, RbdCatalogError> {
    let Some(header) = aggregate
        .rbd_headers
        .iter()
        .find(|header| header.image_id == image_id)
    else {
        return Ok(None);
    };
    let mapping = aggregate
        .directory_mappings
        .iter()
        .find(|mapping| mapping.image_id == image_id)
        .ok_or_else(|| RbdCatalogError::MissingDirectoryMapping {
            image_id: header.image_id.clone(),
        })?;
    let scope = aggregate
        .scopes
        .iter()
        .find(|scope| scope.scope_identity == header.scope_identity)
        .ok_or_else(|| RbdCatalogError::MissingScope {
            image_id: header.image_id.clone(),
        })?;
    build_descriptor(header, &mapping.image_name, scope).map(Some)
}

fn build_descriptor(
    header: &CephBluestoreRbdHeaderRecord,
    image_name: &str,
    scope: &CephBluestoreOmapScopeRecord,
) -> Result<RbdImageDescriptor, RbdCatalogError> {
    let image_id = header.image_id.clone();
    let data_pool_id = header
        .data_pool_id
        .or_else(|| scope_pool_id(scope))
        .ok_or_else(|| RbdCatalogError::MissingDataPool {
            image_id: image_id.clone(),
        })?;
    let features = required_u64(header, header.features_hex.as_deref(), "features")?;
    let operation_features = optional_u64(
        &image_id,
        header.operation_features_hex.as_deref(),
        "operation_features",
    )?;
    if (features & RBD_FEATURE_OPERATIONS != 0) != (operation_features != 0) {
        return Err(RbdCatalogError::InvalidField {
            image_id,
            field: "operation_features",
        });
    }
    let metadata = RbdImageMetadata {
        name: image_name.to_string(),
        id: image_id.clone(),
        object_prefix: required_text(header, header.object_prefix.as_deref(), "object_prefix")?,
        image_size: required_u64(header, header.size_hex.as_deref(), "size")?,
        order: header
            .object_order
            .ok_or_else(|| missing_field(&image_id, "order"))?,
        features,
        stripe_unit: optional_u64(&image_id, header.stripe_unit_hex.as_deref(), "stripe_unit")?,
        stripe_count: optional_u64(
            &image_id,
            header.stripe_count_hex.as_deref(),
            "stripe_count",
        )?,
        data_pool_id,
    };
    Ok(RbdImageDescriptor {
        metadata,
        scope_identity: header.scope_identity.clone(),
        context: RbdReadContext {
            operation_features,
            has_parent: header.parent_key_present,
            snapshot_id: None,
            encrypted: false,
        },
    })
}

fn scope_pool_id(scope: &CephBluestoreOmapScopeRecord) -> Option<i64> {
    match scope.pool_kind.as_str() {
        "perPool" => scope.pool_value_i64,
        "perPg" => scope
            .pool_value_hex
            .as_deref()
            .and_then(|value| parse_pool_hex(value).ok()),
        _ => None,
    }
}

fn parse_pool_hex(value: &str) -> Result<i64, ()> {
    if value.len() != 16
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(());
    }
    let value = u64::from_str_radix(value, 16).map_err(|_| ())?;
    i64::try_from(value).map_err(|_| ())
}

fn required_u64(
    header: &CephBluestoreRbdHeaderRecord,
    value: Option<&str>,
    field: &'static str,
) -> Result<u64, RbdCatalogError> {
    let value = value.ok_or_else(|| missing_field(&header.image_id, field))?;
    parse_hex(&header.image_id, field, value)
}

fn optional_u64(
    image_id: &str,
    value: Option<&str>,
    field: &'static str,
) -> Result<u64, RbdCatalogError> {
    value
        .map(|value| parse_hex(image_id, field, value))
        .unwrap_or(Ok(0))
}

fn required_text(
    header: &CephBluestoreRbdHeaderRecord,
    value: Option<&str>,
    field: &'static str,
) -> Result<String, RbdCatalogError> {
    let value = value.ok_or_else(|| missing_field(&header.image_id, field))?;
    if value.is_empty() || value.contains('\0') {
        return Err(RbdCatalogError::InvalidField {
            image_id: header.image_id.clone(),
            field,
        });
    }
    Ok(value.to_string())
}

fn parse_hex(image_id: &str, field: &'static str, value: &str) -> Result<u64, RbdCatalogError> {
    if value.len() != 16
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(RbdCatalogError::InvalidField {
            image_id: image_id.to_string(),
            field,
        });
    }
    u64::from_str_radix(value, 16).map_err(|_| RbdCatalogError::InvalidField {
        image_id: image_id.to_string(),
        field,
    })
}

fn missing_field(image_id: &str, field: &'static str) -> RbdCatalogError {
    RbdCatalogError::MissingField {
        image_id: image_id.to_string(),
        field,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ceph_reconstruction/rbd_catalog.rs"]
mod tests;
