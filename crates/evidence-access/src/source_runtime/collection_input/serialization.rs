use serde::{Deserialize, Deserializer};

use super::{CollectionInput, MappedCollectionInput, SourceContent};

impl<'de> Deserialize<'de> for CollectionInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "SourceContent",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct PhysicalManifest {
            source_path: String,
            source_kind: domain::DataSourceKind,
            logical_size: u64,
            logical_sha256: String,
            chunk_bytes: u32,
            chunk_sha256: Vec<String>,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Record {
            PhysicalManifest(#[serde(with = "PhysicalManifest")] SourceContent),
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
