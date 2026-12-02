use domain::DataSourcePlatform;
use serde::{Deserialize, Deserializer, Serializer};

pub(super) fn serialize<S: Serializer>(
    platform: &DataSourcePlatform,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(platform.as_storage_str())
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<DataSourcePlatform, D::Error> {
    let value = String::deserialize(deserializer)?;
    DataSourcePlatform::from_storage_str(Some(&value)).map_err(serde::de::Error::custom)
}
