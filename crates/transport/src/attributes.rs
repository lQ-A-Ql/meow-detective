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

pub fn attribute(value: Value) -> Result<wire::AttributeValue, CommandError> {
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

pub fn json(value: wire::AttributeValue) -> Result<Value, CommandError> {
    use wire::attribute_value::Value as Kind;
    let kind = value
        .value
        .ok_or_else(|| CommandError::invalid_input("attribute value is required"))?;
    Ok(match kind {
        Kind::NullValue(_) => Value::Null,
        Kind::Text(value) => Value::String(value),
        Kind::Boolean(value) => Value::Bool(value),
        Kind::UnsignedInteger(value) => Value::Number(value.into()),
        Kind::SignedInteger(value) => Value::Number(value.into()),
        Kind::Real(value) => Value::Number(
            serde_json::Number::from_f64(value)
                .ok_or_else(|| CommandError::invalid_input("attribute number must be finite"))?,
        ),
        Kind::List(value) => Value::Array(
            value
                .values
                .into_iter()
                .map(json)
                .collect::<Result<_, _>>()?,
        ),
        Kind::Object(value) => Value::Object(
            value
                .fields
                .into_iter()
                .map(|(name, value)| Ok((name, json(value)?)))
                .collect::<Result<_, CommandError>>()?,
        ),
    })
}
