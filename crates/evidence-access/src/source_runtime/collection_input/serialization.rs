use serde::{Deserialize, Deserializer};

use super::{CollectionInput, MappedCollectionInput, SourceContent};

impl<'de> Deserialize<'de> for CollectionInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Record {
            PhysicalManifest(SourceContent),
            MappedVersion(Box<MappedCollectionInput>),
        }

        let input = match Record::deserialize(deserializer)? {
            Record::PhysicalManifest(content) => Self::PhysicalManifest(content),
            Record::MappedVersion(mapped) => Self::MappedVersion(mapped),
        };
        input.validate().map_err(serde::de::Error::custom)?;
        Ok(input)
    }
}
