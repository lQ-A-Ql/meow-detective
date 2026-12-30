use super::{invalid, primitives, required, selectors};
use crate::{
    proto::meow::structure::{primitives::v1 as primitive, submission::v1 as wire},
    CommandError,
};
use domain::structure as model;

pub(super) fn input(
    value: wire::StructureSubmission,
) -> Result<model::StructureSubmission, CommandError> {
    let submission = model::StructureSubmission {
        case_id: value.case_id,
        inputs: value
            .inputs
            .into_iter()
            .map(input_reference)
            .collect::<Result<_, _>>()?,
        targets: value
            .targets
            .into_iter()
            .map(selectors::input)
            .collect::<Result<_, _>>()?,
        version_selection: version_input(required(value.version_selection, "version_selection")?)?,
        goals: value
            .goals
            .into_iter()
            .map(primitives::goal_input)
            .collect::<Result<_, _>>()?,
        analysis_profiles: value.analysis_profiles.into_iter().collect(),
        resource_policy: resource_input(required(value.resource_policy, "resource_policy")?)?,
        adapter_hints: value.adapter_hints.into_iter().collect(),
        import_options: value.import_options.map(import_input).transpose()?,
    };
    submission.canonicalized().map_err(|_| invalid())
}

pub(super) fn output(value: &model::StructureSubmission) -> wire::StructureSubmission {
    wire::StructureSubmission {
        case_id: value.case_id.clone(),
        inputs: value
            .inputs
            .iter()
            .map(|value| wire::InputReference {
                input: Some(match value {
                    model::StructureInputRef::Registered { capture } => {
                        wire::input_reference::Input::Registered(primitives::capture(capture))
                    }
                    model::StructureInputRef::Intake { intake } => {
                        wire::input_reference::Input::Intake(intake_output(intake))
                    }
                }),
            })
            .collect(),
        targets: value.targets.iter().map(selectors::output).collect(),
        version_selection: Some(version(&value.version_selection)),
        goals: value
            .goals
            .iter()
            .map(|value| primitives::goal(*value) as i32)
            .collect(),
        analysis_profiles: value.analysis_profiles.iter().cloned().collect(),
        resource_policy: Some(resource(&value.resource_policy)),
        adapter_hints: value.adapter_hints.iter().cloned().collect(),
        import_options: value.import_options.as_ref().map(import_output),
    }
}

fn input_reference(value: wire::InputReference) -> Result<model::StructureInputRef, CommandError> {
    Ok(match required(value.input, "input")? {
        wire::input_reference::Input::Registered(value) => model::StructureInputRef::Registered {
            capture: primitives::capture_input(value)?,
        },
        wire::input_reference::Input::Intake(value) => model::StructureInputRef::Intake {
            intake: model::StructureIntakeRef {
                case_id: value.case_id,
                ticket_id: value.ticket_id,
                source_id: value.source_id,
                acquisition_id: model::AcquisitionId::new(value.acquisition_id)
                    .map_err(|_| invalid())?,
            },
        },
    })
}

pub(super) fn intake_output(value: &model::StructureIntakeRef) -> wire::IntakeReference {
    wire::IntakeReference {
        case_id: value.case_id.clone(),
        ticket_id: value.ticket_id.clone(),
        source_id: value.source_id.clone(),
        acquisition_id: value.acquisition_id.0.clone(),
    }
}

fn version_input(
    value: primitive::VersionSelection,
) -> Result<model::VersionSelection, CommandError> {
    Ok(match required(value.selection, "version selection")? {
        primitive::version_selection::Selection::Current(_) => model::VersionSelection::Current,
        primitive::version_selection::Selection::Storage(value) => {
            model::VersionSelection::Storage {
                selection: super::storage_selection(value)?,
            }
        }
        primitive::version_selection::Selection::ExactViewId(view_id) => {
            model::VersionSelection::Exact { view_id }
        }
        primitive::version_selection::Selection::Historical(value) => {
            model::VersionSelection::Historical {
                boundary: primitives::boundary_input(value)?,
            }
        }
    })
}

fn version(value: &model::VersionSelection) -> primitive::VersionSelection {
    primitive::VersionSelection {
        selection: Some(match value {
            model::VersionSelection::Storage { selection } => {
                primitive::version_selection::Selection::Storage(super::storage::output(selection))
            }
            model::VersionSelection::Current => {
                primitive::version_selection::Selection::Current(primitive::Empty {})
            }
            model::VersionSelection::Exact { view_id } => {
                primitive::version_selection::Selection::ExactViewId(view_id.clone())
            }
            model::VersionSelection::Historical { boundary } => {
                primitive::version_selection::Selection::Historical(primitives::boundary(boundary))
            }
        }),
    }
}

fn resource_input(
    value: wire::ResourcePolicy,
) -> Result<model::StructureResourcePolicy, CommandError> {
    Ok(model::StructureResourcePolicy {
        bytes: value.bytes,
        readers: value.readers,
        handles: value.handles,
        cpu: value.cpu,
        io_domains: value.io_domains,
        priority: match primitive::ReadPriority::try_from(value.priority).map_err(|_| invalid())? {
            primitive::ReadPriority::Interactive => model::ReadPriority::Interactive,
            primitive::ReadPriority::Normal => model::ReadPriority::Normal,
            primitive::ReadPriority::Deferred => model::ReadPriority::Deferred,
            primitive::ReadPriority::Unspecified => return Err(invalid()),
        },
        deadline_unix_ms: value.deadline_unix_ms,
        active_work_items: value.active_work_items,
        page_rows: value.page_rows,
        page_bytes: value.page_bytes,
    })
}

fn resource(value: &model::StructureResourcePolicy) -> wire::ResourcePolicy {
    wire::ResourcePolicy {
        bytes: value.bytes,
        readers: value.readers,
        handles: value.handles,
        cpu: value.cpu,
        io_domains: value.io_domains,
        priority: match value.priority {
            model::ReadPriority::Interactive => primitive::ReadPriority::Interactive,
            model::ReadPriority::Normal => primitive::ReadPriority::Normal,
            model::ReadPriority::Deferred => primitive::ReadPriority::Deferred,
        } as i32,
        deadline_unix_ms: value.deadline_unix_ms,
        active_work_items: value.active_work_items,
        page_rows: value.page_rows,
        page_bytes: value.page_bytes,
    }
}

fn import_input(value: wire::ImportOptions) -> Result<model::StructureImportOptions, CommandError> {
    Ok(model::StructureImportOptions {
        sources: value
            .sources
            .into_iter()
            .map(|value| {
                Ok(model::StructureSourceImportOptions {
                    source_id: value.source_id,
                    source_kind: source_kind(&value.source_kind)?,
                    platform: domain::DataSourcePlatform::parse_explicit(&value.platform)
                        .map_err(|_| invalid())?,
                    profile: value.profile,
                    import_set: value
                        .import_set
                        .map(|value| model::StructureImportSetMember {
                            id: value.id,
                            index: value.index,
                            count: value.count,
                        }),
                })
            })
            .collect::<Result<_, CommandError>>()?,
        analysis_mode: match value.analysis_mode.as_str() {
            "metadataOnly" => model::StructureImportAnalysisMode::MetadataOnly,
            "budgetedContent" => model::StructureImportAnalysisMode::BudgetedContent,
            "fullContent" => model::StructureImportAnalysisMode::FullContent,
            _ => return Err(invalid()),
        },
        max_import_workers: value.max_import_workers,
        max_analysis_workers: value.max_analysis_workers,
    })
}

fn import_output(value: &model::StructureImportOptions) -> wire::ImportOptions {
    wire::ImportOptions {
        sources: value
            .sources
            .iter()
            .map(|value| wire::SourceImportOptions {
                source_id: value.source_id.clone(),
                source_kind: value.source_kind.to_string(),
                platform: value.platform.to_string(),
                profile: value.profile.clone(),
                import_set: value
                    .import_set
                    .as_ref()
                    .map(|value| wire::ImportSetMember {
                        id: value.id.clone(),
                        index: value.index,
                        count: value.count,
                    }),
            })
            .collect(),
        analysis_mode: match value.analysis_mode {
            model::StructureImportAnalysisMode::MetadataOnly => "metadataOnly",
            model::StructureImportAnalysisMode::BudgetedContent => "budgetedContent",
            model::StructureImportAnalysisMode::FullContent => "fullContent",
        }
        .into(),
        max_import_workers: value.max_import_workers,
        max_analysis_workers: value.max_analysis_workers,
    }
}

fn source_kind(value: &str) -> Result<domain::DataSourceKind, CommandError> {
    Ok(match value {
        "e01" => domain::DataSourceKind::E01,
        "raw" => domain::DataSourceKind::Raw,
        "local_disk" => domain::DataSourceKind::LocalDisk,
        "logical_directory" => domain::DataSourceKind::LogicalDirectory,
        "logical_archive" => domain::DataSourceKind::LogicalArchive,
        "android_sparse" => domain::DataSourceKind::AndroidSparse,
        "nested_range" => domain::DataSourceKind::NestedRange,
        "ceph_rbd" => domain::DataSourceKind::CephRbd,
        "ceph_fs" => domain::DataSourceKind::CephFs,
        "lvm_logical_volume" => domain::DataSourceKind::LvmLogicalVolume,
        "md_raid" => domain::DataSourceKind::MdRaid,
        "btrfs_pool" => domain::DataSourceKind::BtrfsPool,
        _ => return Err(invalid()),
    })
}
