use super::EmulationPlanError;

pub(super) fn matches(source: &domain::DataSource) -> Result<bool, EmulationPlanError> {
    let plan = evidence_access::storage_pools::read_lvm_descriptor(&source.source_path)
        .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    let open = || {
        evidence_access::datasource_service::open_evidence_reader(&source.source_path, &source.kind)
    };
    let mut reader = open()?;
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader)
        .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    for candidate in &probe.candidates {
        let fs = evidence_access::file_service::open_source_filesystem(open()?, candidate)
            .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
        if fs.open_file("etc/os-release").is_err() && fs.open_file("usr/lib/os-release").is_err() {
            continue;
        }
        let bytes = fs.read_file_range("etc/fstab", 0, 65537)?;
        if bytes.len() > 65536 {
            return Err(EmulationPlanError::Unsupported(
                "fstab exceeds 64 KiB".into(),
            ));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
        let entries = evidence_access::file_service::linux_root_mount_entries(text);
        if entries.len() != 1 {
            return Ok(false);
        }
        let partition = probe
            .partitions
            .iter()
            .find(|partition| partition.offset == candidate.offset);
        let filesystem_uuid = partition.and_then(|partition| partition.filesystem_uuid.as_deref());
        let partition_uuid =
            partition.and_then(|partition| partition.gpt_partition_uuid.as_deref());
        return Ok(evidence_access::file_service::matches_linux_root_spec(
            &entries[0].1,
            filesystem_uuid,
            partition_uuid,
            Some((&plan.vg_name, &plan.lv_name)),
        ));
    }
    Ok(false)
}
