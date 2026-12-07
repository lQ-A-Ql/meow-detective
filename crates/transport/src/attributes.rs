use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::{proto::meow::common::v1 as wire, CommandError};

pub fn fields(
    values: BTreeMap<String, Value>,
) -> Result<HashMap<String, wire::AttributeValue>, CommandError> {
    values
        .into_iter()
        .map(|(name, value)| Ok((name, attribute(value)?)))
        .collect()
}

fn attribute(value: Value) -> Result<wire::AttributeValue, CommandError> {
    use wire::attribute_value::Value as Kind;
    let value = match value {
        Value::Null => Kind::NullValue(wire::AttributeNull {}),
        Value::Bool(value) => Kind::Boolean(value),
        Value::String(value) => Kind::Text(value),
        Value::Number(value) => {
            if let Some(value) = value.as_u64() {
                Kind::UnsignedInteger(value)
            } else if let Some(value) = value.as_i64() {
                Kind::SignedInteger(value)
            } else {
                Kind::Real(value.as_f64().ok_or_else(|| {
                    CommandError::internal("artifact attribute number is invalid")
                })?)
            }
        }
        Value::Array(values) => Kind::List(wire::AttributeList {
            values: values
                .into_iter()
                .map(attribute)
                .collect::<Result<_, _>>()?,
        }),
        Value::Object(values) => Kind::Object(wire::AttributeObject {
            fields: values
                .into_iter()
                .map(|(name, value)| Ok((name, attribute(value)?)))
                .collect::<Result<_, CommandError>>()?,
        }),
    };
    Ok(wire::AttributeValue { value: Some(value) })
}
