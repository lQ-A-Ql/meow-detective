use std::{fs::File, io, os::windows::io::AsRawHandle};

use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED},
    System::IO::DeviceIoControl,
};

pub(super) fn unsupported(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(code) if code == ERROR_INVALID_FUNCTION as i32 || code == ERROR_NOT_SUPPORTED as i32
    )
}

pub(super) fn query<I, O>(
    file: &File,
    code: u32,
    input: Option<&I>,
    output: &mut [O],
) -> io::Result<usize> {
    let (input, input_bytes) = input.map_or((std::ptr::null(), 0), |value| {
        ((value as *const I).cast(), std::mem::size_of::<I>() as u32)
    });
    let output_bytes = u32::try_from(std::mem::size_of_val(output)).map_err(io::Error::other)?;
    let mut returned = 0;
    // SAFETY: callers supply the Windows API's native input/output structures,
    // initialized writable storage, and a live synchronous device handle.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            code,
            input,
            input_bytes,
            output.as_mut_ptr().cast(),
            output_bytes,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    if returned > output_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage query returned an invalid buffer length",
        ));
    }
    Ok(returned as usize)
}

pub(super) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
