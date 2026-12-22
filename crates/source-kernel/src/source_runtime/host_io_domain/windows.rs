mod device;
mod ioctl;
mod volume;

use std::{collections::BTreeSet, fs::File, io};

use crate::{
    resource_budget::{global_pool, ResourceError, Resources},
    source_runtime::leaf_schedule::HostIoDomainId,
};

pub(super) fn identify(file: &File) -> io::Result<HostIoDomainId> {
    let _permit = global_pool()
        .try_acquire(
            Resources {
                bytes: 256 * 1024,
                metadata: 256 * 1024,
                handles: 1,
                ..Default::default()
            },
            None,
        )
        .map_err(ResourceError::into_io)?;
    let Some(volume) = volume::open(file)? else {
        return Ok(HostIoDomainId::unknown());
    };
    let numbers = match volume::disk_numbers(&volume) {
        Ok(numbers) => numbers,
        Err(error) if ioctl::unsupported(&error) => return Ok(HostIoDomainId::unknown()),
        Err(error) => return Err(error),
    };
    drop(volume);
    let mut devices = BTreeSet::new();
    for number in numbers {
        let Some(identity) = device::identify(number)? else {
            return Ok(HostIoDomainId::unknown());
        };
        devices.insert(identity);
    }
    HostIoDomainId::from_devices(devices).map_err(io::Error::other)
}
