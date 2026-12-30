use serde::{Deserialize, Deserializer};

use super::{CollectionInput, MappedCollectionInput, SourceContent};

impl<'de> Deserialize<'de> for CollectionInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Record {
            PhysicalManifest(SourceContent),
            MappedVersion(Box<MappedCollectionInput>),
            Virtual(Box<super::VirtualDisk>),
            Window {
                input: Box<CollectionInput>,
                windows: Vec<domain::structure::ByteRange>,
            },
        }

        let input = match Record::deserialize(deserializer)? {
            Record::PhysicalManifest(content) => Self::PhysicalManifest(content),
            Record::MappedVersion(mapped) => Self::MappedVersion(mapped),
            Record::Virtual(view) => Self::Virtual(view),
            Record::Window { input, windows } => Self::Window { input, windows },
        };
        input.validate().map_err(serde::de::Error::custom)?;
        Ok(input)
    }
}
