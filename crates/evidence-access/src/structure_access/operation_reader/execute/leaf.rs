use std::{
    io::{self, Seek, SeekFrom},
    sync::Arc,
};

use crate::source_runtime::content::SourceContent;
use domain::structure::{BackingVersionRef, ByteRange, NativeReadTraceKind, ReadOperationNode};

use super::{invalid, Executor, MemberReadFailure};

impl Executor<'_> {
    pub(super) fn read_leaf(
        &mut self,
        node: &ReadOperationNode,
        backing: &BackingVersionRef,
        range: ByteRange,
    ) -> io::Result<Arc<Vec<u8>>> {
        let attempt = self.trace.begin(
            &node.id,
            range,
            "backing",
            None,
            NativeReadTraceKind::Leaf,
            Some(backing),
        )?;
        let mut completed = 0;
        let result = self.read_leaf_bytes(backing, range, &mut completed);
        self.trace.finish(
            attempt,
            &result,
            completed,
            None,
            super::super::trace::TraceControl {
                cancel: self.cancel,
                deadline: self.deadline,
            },
        )?;
        result
    }

    fn read_leaf_bytes(
        &mut self,
        backing: &BackingVersionRef,
        range: ByteRange,
        completed: &mut u64,
    ) -> io::Result<Arc<Vec<u8>>> {
        let source = &backing.capture.source;
        if !self.readers.contains_key(&source.source_id) {
            if !self.dependencies.contains(source) {
                return Err(invalid(
                    "native backing is outside the admitted source dependencies",
                ));
            }
            let reader = self.open_leaf(backing, range)?;
            self.readers.insert(source.source_id.clone(), reader);
        }
        self.charge(range.length())?;
        let opened = self
            .readers
            .get_mut(&source.source_id)
            .expect("native leaf reader was opened");
        if opened.backing != *backing {
            return Err(invalid(
                "native backing identity conflicts with its open reader",
            ));
        }
        let reader = &mut opened.reader;
        reader.validate_read_scope()?;
        range
            .validate(reader.info().size)
            .map_err(io::Error::other)?;
        let mut output = vec![0; range.length() as usize];
        let result = (|| {
            reader.seek(SeekFrom::Start(range.start()))?;
            while *completed < output.len() as u64 {
                evidence_core::reader::check_read_control(self.cancel, self.deadline)?;
                let count = reader.read_with_control(
                    &mut output[*completed as usize..],
                    self.cancel,
                    self.deadline,
                )?;
                if count == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "native member ended early",
                    ));
                }
                *completed += count as u64;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.used_bytes -= output.len();
            evidence_core::reader::check_read_control(self.cancel, self.deadline)?;
            reader.validate_read_scope()?;
            if matches!(
                error.kind(),
                io::ErrorKind::OutOfMemory | io::ErrorKind::Interrupted | io::ErrorKind::TimedOut
            ) {
                return Err(error);
            }
            if error.raw_os_error().is_some()
                || matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::BrokenPipe
                )
            {
                return Err(io::Error::new(error.kind(), MemberReadFailure(error)));
            }
            return Err(error);
        }
        reader.validate_read_scope()?;
        Ok(Arc::new(output))
    }

    fn open_leaf(
        &self,
        backing: &BackingVersionRef,
        range: ByteRange,
    ) -> io::Result<super::super::LeafReader> {
        let (logical_size, store, content, permit, manifest_sha256) =
            self.require_manifest(backing)?;
        let request = crate::structure_access::RegisteredAccessRequest {
            demand: domain::structure::ReadDemand::new(
                backing.capture.source.clone(),
                format!(
                    "source-revision:{}:{}",
                    backing.capture.source.source_id, backing.capture.source.revision
                ),
                domain::structure::ReadIntent::ContentRead,
                domain::structure::ByteRangeSet::new(logical_size, [range])
                    .map_err(io::Error::other)?,
                domain::structure::ReadPriority::Normal,
                self.deadline,
                true,
                vec![self.plan.target_id.clone()],
                domain::structure::ReadVerification::ContentDigest,
            )
            .map_err(io::Error::other)?,
            file_id: None,
        };
        let mut reader = crate::structure_access::registered::plan_registered_access_with_content(
            self.connection,
            self.root,
            request,
            content,
            permit,
            manifest_sha256,
            self.cancel,
        )
        .map_err(io::Error::other)?
        .reader;
        if self.fresh {
            reader.configure_fresh_read();
        }
        Ok(super::super::LeafReader {
            backing: backing.clone(),
            reader,
            _store: store,
        })
    }

    fn require_manifest(
        &self,
        backing: &BackingVersionRef,
    ) -> io::Result<(
        u64,
        Arc<persistence_source::fjall::SourceStore>,
        SourceContent,
        source_kernel::resource_budget::ResourcePermit,
        String,
    )> {
        let control = persistence_source::control::open_registered_source_db_read_only(
            self.connection,
            self.root,
            &domain::DataSourceId(backing.capture.source.source_id.clone()),
        )
        .map_err(io::Error::other)?;
        let store = persistence_source::runtime::require_source_store(&control)
            .map_err(io::Error::other)?;
        let (content, manifest_permit) = crate::source_runtime::content::load_registered_content(
            self.connection,
            self.root,
            &backing.capture.source,
        )
        .map_err(io::Error::other)?;
        let binding =
            persistence_source::repositories::physical_content_repo::read_physical_content_binding(
                &control,
                &backing.capture.source,
            )
            .map_err(io::Error::other)?;
        if backing.content_manifest_sha256.as_deref() != Some(binding.manifest_sha256.as_str()) {
            return Err(invalid(
                "physical manifest differs from the native read plan",
            ));
        }
        Ok((
            content.logical_size,
            store,
            content,
            manifest_permit,
            binding.manifest_sha256,
        ))
    }
}
