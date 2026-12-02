use std::{
    ffi::OsStr,
    fs::File,
    io,
    mem::{offset_of, size_of},
};

use windows_sys::Win32::{
    Storage::FileSystem::{
        BusTypeFileBackedVirtual, BusTypeSpaces, BusTypeUnknown, BusTypeVirtual, FILE_DEVICE_DISK,
    },
    System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_GET_DEVICE_NUMBER,
        IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DESCRIPTOR_HEADER, STORAGE_DEVICE_DESCRIPTOR,
        STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
    },
};

use super::{
    ioctl::{invalid, query, unsupported},
    volume::open_device,
};
use crate::resource_budget::{ResourceError, ResourceKind};

pub(super) fn identify(number: u32) -> io::Result<Option<String>> {
    let file = open_device(OsStr::new(&format!(r"\\.\PhysicalDrive{number}")))?;
    let mut identity = STORAGE_DEVICE_NUMBER::default();
    let returned = match query::<(), _>(
        &file,
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        None,
        std::slice::from_mut(&mut identity),
    ) {
        Ok(returned) => returned,
        Err(error) if unsupported(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    if returned < size_of::<STORAGE_DEVICE_NUMBER>()
        || identity.DeviceNumber != number
        || identity.DeviceType != FILE_DEVICE_DISK
    {
        return Err(invalid(
            "volume disk number differs from its native storage device",
        ));
    }
    let bus = match bus_type(&file) {
        Ok(bus) => bus,
        Err(error) if unsupported(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    if [
        BusTypeUnknown,
        BusTypeVirtual,
        BusTypeFileBackedVirtual,
        BusTypeSpaces,
    ]
    .contains(&bus)
    {
        return Ok(None);
    }
    Ok(Some(format!(
        "windows-storage-device-v1:{}:{}",
        identity.DeviceType, identity.DeviceNumber
    )))
}

fn bus_type(file: &File) -> io::Result<i32> {
    let input = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut header = STORAGE_DESCRIPTOR_HEADER::default();
    let returned = query(
        file,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(&input),
        std::slice::from_mut(&mut header),
    )?;
    if returned < size_of::<STORAGE_DESCRIPTOR_HEADER>()
        || (header.Size as usize) < offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawDeviceProperties)
    {
        return Err(invalid("storage device descriptor header is incomplete"));
    }
    if header.Size > 64 * 1024 {
        return Err(ResourceError::Limit {
            resource: ResourceKind::Metadata,
            required: u64::from(header.Size),
            limit: 64 * 1024,
        }
        .into_io());
    }
    let mut buffer = vec![0u64; (header.Size as usize).div_ceil(size_of::<u64>())];
    let returned = query(
        file,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(&input),
        &mut buffer,
    )?;
    if returned < header.Size as usize {
        return Err(invalid("storage device descriptor is incomplete"));
    }
    // SAFETY: the initialized u64 buffer has native alignment. The validated
    // fixed prefix contains both scalar SDK fields; variable properties are unused.
    let (size, bus) = unsafe {
        let descriptor = buffer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>();
        ((*descriptor).Size, (*descriptor).BusType)
    };
    if size != header.Size {
        return Err(invalid(
            "storage device descriptor changed during the query",
        ));
    }
    Ok(bus)
}
