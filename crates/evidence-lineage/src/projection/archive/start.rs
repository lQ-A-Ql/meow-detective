use std::{sync::atomic::AtomicBool, time::Instant};

use persistence_source::ArchiveWriter;
use persistence_sqlite::repositories::{EvidenceLineageRepo, ProjectionSession};
use persistence_sqlite::CaseWriteSession;
use source_kernel::resources::{current_pool, Resources};

use super::{kind, measure_wall, ArchiveBuild, Error, RecoveredLineage, Result};

impl ArchiveBuild {
    pub(super) fn start(
        connection: &CaseWriteSession,
        session: &mut ProjectionSession,
        recovered: &RecoveredLineage,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<Option<Self>> {
        let manifest = &recovered.pages.manifest;
        let kind = kind(manifest).ok_or(Error::Binding)?;
        let source = manifest.binding.receipt.generation().source_revision();
        let repo = EvidenceLineageRepo::new(connection);
        let prior_sequence =
            repo.archive_sequence(&source.case_id, &source.source_id, source.revision, kind)?;
        let permit = current_pool().try_acquire(
            Resources {
                bytes: 40 * 1024 * 1024,
                handles: 8 + u64::from(kind == "native-processing"),
                ..Default::default()
            },
            Some(cancel),
        )?;
        let previous = if prior_sequence != 0 {
            let previous: Vec<_> = repo
                .archives_for_source(
                    &source.case_id,
                    &source.source_id,
                    source.revision,
                    prior_sequence,
                )?
                .into_iter()
                .filter(|r| r.seal.kind == kind)
                .collect();
            if let Some(end) = until {
                if !measure_wall("lineageArchiveLookupTurn", || {
                    session.advance_source_archive_lookup(
                        connection,
                        source,
                        Some(kind),
                        prior_sequence,
                        cancel,
                        end,
                    )
                })? {
                    return Ok(None);
                }
            }
            Some(measure_wall("lineageArchiveHistoryIndex", || {
                session.prepare_assertion_history(connection, previous, cancel)
            })?)
        } else {
            None
        };
        let object_version = if kind == "native-processing" {
            source_kernel::source_runtime::object_version_for_revision(connection, source)?
        } else {
            None
        };
        let root = connection.case_root()?.ok_or(Error::Binding)?;
        let writer = ArchiveWriter::begin(
            &root,
            &recovered.pages.identity.publication_sha256,
            prior_sequence,
            &manifest.binding.receipt,
            kind,
            manifest.fact_count - 1,
        )?;
        Ok(Some(Self {
            writer,
            previous,
            object_version,
            _permit: permit,
        }))
    }
}
