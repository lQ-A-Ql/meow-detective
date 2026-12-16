use std::io;

use persistence_source::{runtime::ReadOnlySourceStorageHandle, SourceReadAccess};
use persistence_sqlite::CaseReadAccess;

use super::{snapshot, Database, Generation, GenerationControl, SourceReadScope};
use crate::source_runtime::SourceInvalidated;

struct GenerationCheck {
    data_version: i64,
    replacement: Option<(String, ReadOnlySourceStorageHandle)>,
}

#[cfg(test)]
#[path = "../../../tests/unit/read_scope_validation.rs"]
mod tests;

impl SourceReadScope {
    pub fn validate_lease(&self) -> io::Result<()> {
        for physical in &self.0.physical {
            physical.validate_epoch()?;
        }
        for lease in &self.0.leases {
            lease.validate()?;
        }
        Ok(())
    }

    pub fn validate_physical(&self) -> io::Result<()> {
        for physical in &self.0.physical {
            physical.validate()?;
        }
        Ok(())
    }

    pub fn validate_epoch(&self) -> io::Result<()> {
        self.validate_physical()?;
        self.validate_lease()
    }

    pub fn validate_cached(&self) -> io::Result<()> {
        self.validate_current(false)
    }

    pub fn validate_full(&self) -> io::Result<()> {
        self.validate_current(true)
    }

    fn validate_current(&self, full: bool) -> io::Result<()> {
        self.validate_epoch()?;
        let mut database = self
            .0
            .database
            .lock()
            .map_err(|_| io::Error::other("source scope lock poisoned"))?;
        let case_version = database
            .connection
            .data_version()
            .map_err(io::Error::other)?;
        if !self.0.published_generation && (full || Some(case_version) != database.data_version) {
            self.verify_database(&mut database)?;
        }
        let mut control = self
            .0
            .generation
            .as_ref()
            .map(|generation| generation.control.lock())
            .transpose()
            .map_err(|_| io::Error::other("source control lock poisoned"))?;
        let verified = match (&self.0.generation, &control) {
            (Some(generation), Some(control)) => {
                Some(self.verify_generation(generation, control, full)?)
            }
            _ => None,
        };
        self.validate_epoch()?;
        database.data_version = Some(case_version);
        if let (Some(control), Some(verified)) = (&mut control, verified) {
            control.data_version = Some(verified.data_version);
            if let Some((binding, current)) = verified.replacement {
                control.verified_binding = binding;
                control.current = current;
            }
        }
        Ok(())
    }

    fn verify_database(&self, database: &mut Database) -> io::Result<()> {
        let expected = &database.snapshot;
        snapshot::read_snapshot(&mut database.connection, |transaction| {
            let current = if self.0.physical_content {
                snapshot::capture_physical(transaction, &self.0.source, &self.0.dependencies)?
            } else if self.0.published_generation {
                snapshot::capture_published_generation(
                    transaction,
                    &self.0.source,
                    &self.0.dependencies,
                )?
            } else {
                snapshot::capture(transaction, &self.0.source, &self.0.dependencies)?
            };
            if &current != expected {
                return Err(io::Error::other(SourceInvalidated));
            }
            Ok(())
        })
    }
    fn verify_generation(
        &self,
        generation: &Generation,
        control: &GenerationControl,
        full: bool,
    ) -> io::Result<GenerationCheck> {
        let version = control
            .connection
            .data_version()
            .map_err(io::Error::other)?;
        if self.0.published_generation {
            if snapshot::manifest_identity(&generation.native, &self.0.source.source_id)?
                != self.0.manifest_identity
            {
                return Err(io::Error::other(SourceInvalidated));
            }
            return Ok(GenerationCheck {
                data_version: version,
                replacement: None,
            });
        }
        let replacement = if full || Some(version) != control.data_version {
            let binding = control
                .connection
                .generation_name()
                .map_err(io::Error::other)?;
            if binding == control.verified_binding {
                None
            } else {
                let current = if binding == generation.binding {
                    generation.native.clone()
                } else {
                    persistence_source::runtime::open_source_read_only(
                        &generation.root,
                        &self.0.source.source_id,
                    )
                    .map_err(io::Error::other)?
                };
                Some((binding, current))
            }
        } else {
            None
        };
        let (binding, current) = replacement
            .as_ref()
            .map(|(binding, current)| (binding.as_str(), current))
            .unwrap_or((&control.verified_binding, &control.current));
        let source = &self.0.source.source_id;
        if snapshot::manifest_identity(&generation.native, source)? != self.0.manifest_identity
            || binding != generation.binding
                && snapshot::manifest_identity(current, source)? != self.0.manifest_identity
        {
            return Err(io::Error::other(SourceInvalidated));
        }
        Ok(GenerationCheck {
            data_version: version,
            replacement,
        })
    }
}
