use std::{collections::BTreeSet, fs::File, io};

use super::leaf_schedule::HostIoDomainId;

#[cfg(windows)]
mod windows;

/// Resolves only already-open backing handles; source paths never identify devices.
pub fn identify_host_io_domain<'a>(
    files: impl IntoIterator<Item = &'a File>,
) -> io::Result<HostIoDomainId> {
    let mut devices = BTreeSet::new();
    for file in files {
        #[cfg(windows)]
        let domain = windows::identify(file)?;
        #[cfg(not(windows))]
        let domain = {
            file.metadata()?;
            HostIoDomainId::unknown()
        };
        if domain.as_known().is_none() {
            return Ok(HostIoDomainId::unknown());
        }
        devices.extend(domain.device_keys().iter().cloned());
    }
    if devices.is_empty() {
        Ok(HostIoDomainId::unknown())
    } else {
        HostIoDomainId::from_devices(devices).map_err(io::Error::other)
    }
}
