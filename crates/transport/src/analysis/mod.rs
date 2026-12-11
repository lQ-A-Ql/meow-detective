use domain::analysis_query as model;

use crate::{proto::meow::analysis::v1 as wire, CommandError};

macro_rules! field {
    (receipt, $value:expr) => {
        $value.as_ref().map(crate::receipt_reference::to_proto)
    };
    (direct, $value:expr) => {
        $value.into()
    };
    (list, $value:expr) => {
        $value
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, CommandError>>()?
    };
    (required, $value:expr) => {
        Some($value.try_into()?)
    };
    (optional, $value:expr) => {
        $value.map(TryInto::try_into).transpose()?
    };
    (integer, $value:expr) => {
        $value.map(Into::into)
    };
    (map, $value:expr) => {
        $value.into_iter().collect()
    };
    (time, $value:expr) => {
        Some(super::evidence_time($value))
    };
    (optional_time, $value:expr) => {
        $value.map(super::evidence_time)
    };
    (status, $value:expr) => {
        super::parse_status($value) as i32
    };
    (governance_enum, $value:expr) => {
        super::governance::GovernanceEnum::wire($value)
    };
    (attrs, $value:expr) => {
        Some(crate::proto::meow::common::v1::AttributeObject {
            fields: crate::attributes::fields($value.into_iter().collect())?,
        })
    };
    (reference, $value:expr) => {
        Some(
            crate::evidence_reference::to_proto(&$value)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        )
    };
    (optional_reference, $value:expr) => {
        $value
            .map(|value| {
                crate::evidence_reference::to_proto(&value)
                    .map_err(|error| CommandError::internal(error.to_string()))
            })
            .transpose()?
    };
}

macro_rules! message {
    ($model:ident => $wire:ident { $($name:ident: $kind:ident),* $(,)? }) => {
        impl TryFrom<model::$model> for wire::$wire {
            type Error = CommandError;
            fn try_from(value: model::$model) -> Result<Self, Self::Error> {
                Ok(Self { $($name: field!($kind, value.$name)),* })
            }
        }
    };
}

macro_rules! collection {
    ($model:ident => $wire:ident) => {
        impl TryFrom<Vec<model::$model>> for wire::$wire {
            type Error = CommandError;
            fn try_from(value: Vec<model::$model>) -> Result<Self, Self::Error> {
                Ok(Self {
                    items: value
                        .into_iter()
                        .map(TryInto::try_into)
                        .collect::<Result<_, _>>()?,
                })
            }
        }
    };
}

mod browser;
mod cluster;
mod email;
mod events;
mod governance;
mod linux;
pub mod mcp;
mod plugin;
mod registry;
pub mod requests;
mod responses;
mod system;
mod values;

impl TryFrom<model::AnalysisRecordIdentityDto> for wire::AnalysisRecordIdentity {
    type Error = CommandError;
    fn try_from(value: model::AnalysisRecordIdentityDto) -> Result<Self, Self::Error> {
        Ok(Self {
            evidence_ref: Some(
                crate::evidence_reference::to_proto(&value.evidence_ref)
                    .map_err(|error| CommandError::internal(error.to_string()))?,
            ),
            origin: Some(crate::artifacts::result_origin(value.origin)),
        })
    }
}

pub use responses::*;
use values::{evidence_time, parse_status};
