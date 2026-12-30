use std::{ffi::c_void, ptr, slice};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND, FILETIME};
use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};
use zeroize::{Zeroize, Zeroizing};

use super::{wide_null, CredentialPlatformError};

struct CredentialAllocation(*mut CREDENTIALW);

impl Drop for CredentialAllocation {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        // SAFETY: `CredReadW` allocated this `CREDENTIALW` and its blob. We hold
        // unique ownership, wipe exactly `CredentialBlobSize` bytes when non-null,
        // and release the allocation once with `CredFree`.
        unsafe {
            let credential = &mut *self.0;
            if !credential.CredentialBlob.is_null() && credential.CredentialBlobSize != 0 {
                slice::from_raw_parts_mut(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .zeroize();
            }
            CredFree(self.0.cast::<c_void>());
        }
    }
}

pub fn read_generic_credential(
    target: &str,
) -> Result<Option<Zeroizing<Vec<u8>>>, CredentialPlatformError> {
    let target = wide_null(target);
    let mut credential = ptr::null_mut();
    // SAFETY: `target` is NUL-terminated and stays live across the call;
    // `credential` is an initialized out-pointer wrapped on success.
    let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
    if ok == 0 {
        let code = last_error();
        return if code == ERROR_NOT_FOUND {
            Ok(None)
        } else {
            Err(CredentialPlatformError::OsError(hresult_from_win32(code)))
        };
    }
    let allocation = CredentialAllocation(credential);
    if allocation.0.is_null() {
        return Err(CredentialPlatformError::OsError(-1));
    }
    // SAFETY: `allocation` owns a live `CREDENTIALW` returned by `CredReadW`.
    let credential_ref = unsafe { &*allocation.0 };
    if credential_ref.CredentialBlob.is_null() {
        return Err(CredentialPlatformError::NullBlob);
    }
    // SAFETY: `CredReadW` guarantees `CredentialBlob` covers `CredentialBlobSize` bytes.
    let bytes = unsafe {
        slice::from_raw_parts(
            credential_ref.CredentialBlob,
            credential_ref.CredentialBlobSize as usize,
        )
    };
    Ok(Some(Zeroizing::new(bytes.to_vec())))
}

pub fn write_generic_credential(
    target: &str,
    username: &str,
    comment: &str,
    blob: &[u8],
) -> Result<(), CredentialPlatformError> {
    let mut target = wide_null(target);
    let mut username = wide_null(username);
    let mut comment = wide_null(comment);
    let blob_len = u32::try_from(blob.len()).map_err(|_| CredentialPlatformError::BlobTooLarge)?;
    let credential = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        Comment: comment.as_mut_ptr(),
        LastWritten: FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        },
        CredentialBlobSize: blob_len,
        CredentialBlob: blob.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: ptr::null_mut(),
        TargetAlias: ptr::null_mut(),
        UserName: username.as_mut_ptr(),
    };
    // SAFETY: Every pointer in `credential` references a live buffer for the
    // synchronous call. `CredWriteW` copies input bytes and retains no pointers.
    let ok = unsafe { CredWriteW(&credential, 0) };
    if ok == 0 {
        Err(CredentialPlatformError::OsError(hresult_from_win32(
            last_error(),
        )))
    } else {
        Ok(())
    }
}

pub fn delete_generic_credential(target: &str) -> Result<bool, CredentialPlatformError> {
    let target = wide_null(target);
    // SAFETY: `target` is a live NUL-terminated UTF-16 string not retained by the API.
    let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
    if ok != 0 {
        return Ok(true);
    }
    let code = last_error();
    if code == ERROR_NOT_FOUND {
        Ok(false)
    } else {
        Err(CredentialPlatformError::OsError(hresult_from_win32(code)))
    }
}

fn last_error() -> u32 {
    // SAFETY: `GetLastError` reads thread-local error state with no pointers.
    unsafe { GetLastError() }
}

fn hresult_from_win32(code: u32) -> i32 {
    let signed = code as i32;
    if signed <= 0 {
        signed
    } else {
        ((code & 0xFFFF) | 0x8007_0000) as i32
    }
}
