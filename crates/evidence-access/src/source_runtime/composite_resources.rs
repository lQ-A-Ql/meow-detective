use std::{io, path::Path, sync::Arc};

use domain::DataSourceKind;
use evidence_core::reader::ReaderAllocationScope;
use source_kernel::resources::current_pool;
use source_kernel::source_runtime::WorkspaceAdmission;

use super::{
    collection_input::{CollectionInput, NativeCollectionMapping},
    snapshot::SourceSnapshot,
};
use crate::{
    datasource_service::LvmDiscoverySource,
    mdraid::{MdRaidArrayPlan, MdRaidMemberOrigin},
};

pub(crate) type PreparedHandleCount<'a> = dyn Fn(&CollectionInput) -> io::Result<u64> + 'a;
type PhysicalInput<'a> = (&'a str, &'a DataSourceKind, Option<u64>, bool);

pub(crate) fn require_mdraid(
    plan: &MdRaidArrayPlan,
    scope: Option<&Arc<dyn ReaderAllocationScope>>,
) -> io::Result<()> {
    let mut physical = Vec::new();
    mdraid_inputs(plan, &mut physical)?;
    require_capacity(&physical, scope)
}

pub(crate) fn require_inputs<'a>(
    inputs: impl IntoIterator<Item = &'a CollectionInput>,
    scope: Option<&Arc<dyn ReaderAllocationScope>>,
    prepared: Option<&PreparedHandleCount<'_>>,
) -> io::Result<()> {
    let mut physical = Vec::new();
    for input in inputs {
        collect_input(input, prepared, &mut physical)?;
    }
    require_capacity(&physical, scope)
}

fn require_capacity(
    physical: &[PhysicalInput<'_>],
    scope: Option<&Arc<dyn ReaderAllocationScope>>,
) -> io::Result<()> {
    let readers = u64::try_from(physical.len()).map_err(invalid)?;
    let pool = WorkspaceAdmission(current_pool());
    let require = |handles| {
        pool.require_reader_capacity(readers, handles)?;
        if let Some(scope) = scope {
            scope.require_reader_capacity(readers, handles)?;
        }
        Ok::<_, io::Error>(())
    };
    require(0)?;
    let mut handles = 0u64;
    let mut peak_handles = 0u64;
    for (path, kind, known_handles, needs_raw_parse) in physical {
        let input_handles = match known_handles {
            Some(handles) => *handles,
            None => {
                let snapshot = SourceSnapshot::capture_images(&[LvmDiscoverySource::new(
                    path,
                    (*kind).clone(),
                )])?;
                u64::try_from(snapshot.paths().count()).map_err(invalid)?
            }
        };
        handles = handles
            .checked_add(input_handles)
            .ok_or_else(|| invalid("composite reader handle count overflows"))?;
        peak_handles = peak_handles.max(
            handles
                .checked_add(u64::from(*needs_raw_parse))
                .ok_or_else(|| invalid("composite parser handle count overflows"))?,
        );
    }
    require(peak_handles)
}

fn collect_input<'a>(
    input: &'a CollectionInput,
    prepared: Option<&PreparedHandleCount<'_>>,
    physical: &mut Vec<PhysicalInput<'a>>,
) -> io::Result<()> {
    match input {
        CollectionInput::Window { input, .. } => collect_input(input, prepared, physical),
        CollectionInput::Virtual(view) => {
            view.backing.validate()?;
            physical.push((
                &view.locator,
                &view.kind,
                Some(view.backing.paths().count() as u64),
                false,
            ));
            Ok(())
        }
        CollectionInput::PhysicalManifest(content) => {
            let handles = match prepared {
                Some(count) => count(input)?,
                None => {
                    let snapshot = input
                        .validated_physical_snapshot()
                        .map_err(io::Error::other)?
                        .ok_or_else(|| invalid("physical snapshot is missing"))?;
                    u64::try_from(snapshot.paths().count()).map_err(invalid)?
                }
            };
            #[cfg(windows)]
            let handles = super::snapshot::read_window::ReadWindow::combined_handles(handles)?;
            physical.push((
                &content.source_path,
                &content.source_kind,
                Some(handles),
                prepared.is_none() && content.source_kind == DataSourceKind::Raw,
            ));
            Ok(())
        }
        CollectionInput::MappedVersion(input) => match &input.mapping {
            NativeCollectionMapping::Md(plan) => mdraid_inputs(plan, physical),
            NativeCollectionMapping::Lvm(plan) => {
                for source in &plan.sources {
                    collect_input(&source.content, None, physical)?;
                }
                Ok(())
            }
        },
    }
}

fn mdraid_inputs<'a>(
    plan: &'a MdRaidArrayPlan,
    physical: &mut Vec<PhysicalInput<'a>>,
) -> io::Result<()> {
    for member in &plan.members {
        match &member.origin {
            MdRaidMemberOrigin::Direct {
                source_path,
                source_kind,
                ..
            } => collect_input(find_input(plan, source_path, source_kind)?, None, physical)?,
            MdRaidMemberOrigin::Lvm { identity, .. } => {
                for source in &identity.pv_sources {
                    let kind = source
                        .source_kind
                        .as_ref()
                        .ok_or_else(|| invalid("LVM member source kind is missing"))?;
                    collect_input(find_input(plan, &source.source_path, kind)?, None, physical)?;
                }
            }
        }
    }
    Ok(())
}

fn find_input<'a>(
    plan: &'a MdRaidArrayPlan,
    path: &str,
    kind: &DataSourceKind,
) -> io::Result<&'a CollectionInput> {
    let path = Path::new(path).canonicalize()?;
    plan.source_content
        .iter()
        .find(|content| {
            Path::new(content.source_path()) == path.as_path() && content.source_kind() == kind
        })
        .ok_or_else(|| invalid("MD member content binding is missing"))
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
