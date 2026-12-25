use super::super::{Error, Result};
use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};
use persistence_sqlite::repositories::ArchiveSeal;
use serde::{
    de::{self, IgnoredAny, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use std::fmt;

#[derive(Deserialize)]
struct RawRecordRefs {
    version: RawVersion,
    execution: RawExecution,
}

#[derive(Deserialize)]
struct RawVersion {
    definition: RawDefinition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDefinition {
    subject: RawFileRef,
    fixed_inputs: Vec<RawFileRef>,
}

#[derive(Deserialize)]
struct RawExecution {
    subject: RawFileRef,
    verification: RawVerification,
}

#[derive(Deserialize)]
struct RawVerification {
    receipt: RawReceipt,
}

#[derive(Deserialize)]
struct RawReceipt {
    id: String,
}

struct RawFileRef(Option<(GenerationRef, FileEntryId)>);

struct KindIsFile(bool);

impl<'de> Deserialize<'de> for KindIsFile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct KindVisitor;

        impl Visitor<'_> for KindVisitor {
            type Value = KindIsFile;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("evidence reference kind")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Self::Value, E> {
                Ok(KindIsFile(value == "file"))
            }
        }

        deserializer.deserialize_str(KindVisitor)
    }
}

enum RefField {
    Kind,
    Generation,
    FileEntryId,
    Other,
}

impl<'de> Deserialize<'de> for RefField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct FieldVisitor;

        impl Visitor<'_> for FieldVisitor {
            type Value = RefField;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("evidence reference field")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Self::Value, E> {
                Ok(match value {
                    "kind" => RefField::Kind,
                    "generation" => RefField::Generation,
                    "fileEntryId" => RefField::FileEntryId,
                    _ => RefField::Other,
                })
            }
        }

        deserializer.deserialize_str(FieldVisitor)
    }
}

impl<'de> Deserialize<'de> for RawFileRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct RefVisitor;

        impl<'de> Visitor<'de> for RefVisitor {
            type Value = RawFileRef;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("evidence reference object")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut is_file = None;
                let mut generation = None;
                let mut file_entry_id = None;
                let mut saw_other = false;
                while let Some(field) = map.next_key::<RefField>()? {
                    match field {
                        RefField::Kind => {
                            if is_file.is_some() {
                                return Err(de::Error::duplicate_field("kind"));
                            }
                            is_file = Some(map.next_value::<KindIsFile>()?.0);
                        }
                        RefField::Generation if is_file == Some(false) => {
                            map.next_value::<IgnoredAny>()?;
                        }
                        RefField::Generation => {
                            if generation.is_some() {
                                return Err(de::Error::duplicate_field("generation"));
                            }
                            generation = Some(map.next_value::<GenerationRef>()?);
                        }
                        RefField::FileEntryId if is_file == Some(false) => {
                            map.next_value::<IgnoredAny>()?;
                        }
                        RefField::FileEntryId => {
                            if file_entry_id.is_some() {
                                return Err(de::Error::duplicate_field("fileEntryId"));
                            }
                            file_entry_id = Some(map.next_value::<FileEntryId>()?);
                        }
                        RefField::Other => {
                            saw_other = true;
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                let Some(is_file) = is_file else {
                    return Err(de::Error::missing_field("kind"));
                };
                if !is_file {
                    return Ok(RawFileRef(None));
                }
                if saw_other {
                    return Err(de::Error::custom("unexpected field in file reference"));
                }
                let generation =
                    generation.ok_or_else(|| de::Error::missing_field("generation"))?;
                let file_entry_id =
                    file_entry_id.ok_or_else(|| de::Error::missing_field("fileEntryId"))?;
                Ok(RawFileRef(Some((generation, file_entry_id))))
            }
        }

        deserializer.deserialize_map(RefVisitor)
    }
}

/// Extract only `File` references from a Merkle-verified archive record without
/// deserializing the full assertion payload or execution link.
pub(super) fn visit_file_references(
    seal: &ArchiveSeal,
    scope: &SourceRevisionRef,
    bytes: &[u8],
    visit: &mut impl FnMut(&str, &GenerationRef, &str) -> Result<()>,
) -> Result<()> {
    let raw: RawRecordRefs = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    let refs = std::iter::once(raw.version.definition.subject)
        .chain(raw.version.definition.fixed_inputs)
        .chain(std::iter::once(raw.execution.subject));
    for item in refs {
        let Some((generation, file_entry_id)) = item.0 else {
            continue;
        };
        if generation.source_revision().case_id != scope.case_id {
            continue;
        }
        let reference = EvidenceRef::file(generation, file_entry_id)?;
        visit(
            &reference.canonical_id()?,
            reference.generation().expect("file generation"),
            reference.local_id().expect("file id"),
        )?;
    }
    Ok(())
}
