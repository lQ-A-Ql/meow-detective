use std::{path::Path, sync::Arc};

use domain::{CaseId, DataSourceId, FileEntryId};
use source_kernel::source_runtime::read_scope::SourceReadScope;

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{
        viewer::{descriptor_for_file_with_cache, read_file_bytes_for_descriptor_with_context},
        FileServiceError, SourceReadSession,
    },
    source_runtime::snapshot::SourceSnapshot,
};

pub(crate) struct PreparedSourceFile {
    session: SourceReadSession,
    file: FileEntryId,
    snapshot: Option<SourceSnapshot>,
}

impl PreparedSourceFile {
    pub(crate) fn open(
        root: &Path,
        case: &CaseId,
        source: &DataSourceId,
        file: FileEntryId,
        scope: SourceReadScope,
        bitlocker: Option<&Arc<BitLockerUnlockRegistry>>,
    ) -> Result<Self, FileServiceError> {
        if scope.source().case_id != case.0 || scope.source().source_id != source.0 {
            return Err(FileServiceError::security(
                "prepared file scope belongs to another case or source",
            ));
        }
        let mut session = SourceReadSession::open_bound(root, scope)?.configured(|context| {
            let context = context.for_bounded_read();
            Ok(match bitlocker {
                Some(runtime) => context.with_bitlocker_runtime(runtime.clone()),
                None => context,
            })
        })?;
        let snapshot = session.with_context(|context| {
            let descriptor = descriptor_for_file_with_cache(&mut *context, &file)?;
            let path = match descriptor.source_kind.as_str() {
                "logical_directory" => Some(crate::file_service::get_file_path_for_entry(
                    context, &file.0,
                )?),
                "logical_archive" => Some(descriptor.source_path.into()),
                _ => None,
            };
            path.map(|path| SourceSnapshot::capture(&[path]).map_err(Into::into))
                .transpose()
        })?;
        Ok(Self {
            session,
            file,
            snapshot,
        })
    }

    pub(crate) fn read_range(
        &mut self,
        offset: u64,
        length: usize,
    ) -> Result<Vec<u8>, FileServiceError> {
        if let Some(snapshot) = &self.snapshot {
            snapshot.validate()?;
        }
        let mut bytes = self.session.with_context(|context| {
            let descriptor = descriptor_for_file_with_cache(&mut *context, &self.file)?;
            read_file_bytes_for_descriptor_with_context(context, &descriptor, offset, length as u32)
        })?;
        if let Some(snapshot) = &self.snapshot {
            if let Err(error) = snapshot.validate() {
                bytes.fill(0);
                return Err(error.into());
            }
        }
        Ok(bytes)
    }
}
