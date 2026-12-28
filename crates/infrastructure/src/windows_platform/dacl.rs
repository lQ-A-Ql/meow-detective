use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HLOCAL,
};
use windows_sys::Win32::Security::Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl, IsValidSid, TokenUser,
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, DACL_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
use windows_sys::Win32::System::Memory::{LocalAlloc, LPTR};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `OwnedHandle` exclusively owns the live token handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct OwnedLocal(HLOCAL);

impl Drop for OwnedLocal {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `OwnedLocal` exclusively owns memory returned by `LocalAlloc`.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

fn current_user() -> io::Result<OwnedLocal> {
    let mut handle: HANDLE = ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `GetCurrentProcess` returns a borrowed pseudo-handle; on success
    // `OpenProcessToken` returns a distinct handle wrapped immediately in
    // `OwnedHandle`. The null output buffer queries only the required length.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle(handle);
        if GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut length) == 0 {
            let error = GetLastError();
            if error != ERROR_INSUFFICIENT_BUFFER {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
        }
        token
    };
    if (length as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::other("invalid token user size"));
    }
    // SAFETY: `LocalAlloc` returns zero-initialized, aligned memory sized to
    // the exact byte count reported above and released via `OwnedLocal`.
    unsafe {
        let memory = LocalAlloc(LPTR, length as usize);
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let user = OwnedLocal(memory);
        if GetTokenInformation(token.0, TokenUser, user.0, length, &mut length) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(user)
    }
}

fn user_acl() -> io::Result<OwnedLocal> {
    let user = current_user()?;
    // SAFETY: `user.0` holds a live `TOKEN_USER` buffer; the SID is validated
    // before measuring its length and copying it into the freshly initialized ACL.
    unsafe {
        let sid: PSID = (*user.0.cast::<TOKEN_USER>()).User.Sid;
        if IsValidSid(sid) == 0 {
            return Err(io::Error::other("current user SID is invalid"));
        }
        let length = size_of::<ACL>()
            + std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart)
            + GetLengthSid(sid) as usize;
        let raw = LocalAlloc(LPTR, length);
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let memory = OwnedLocal(raw);
        let acl = memory.0.cast::<ACL>();
        if InitializeAcl(acl, length as u32, ACL_REVISION) == 0 {
            return Err(io::Error::last_os_error());
        }
        if AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS, sid) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(memory)
    }
}

pub fn restrict_file_to_current_user(path: &Path) -> io::Result<()> {
    let acl = user_acl()?;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let info = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
    // SAFETY: `wide` is NUL-terminated and `acl.0` points to a valid initialized
    // ACL for the full duration of the synchronous call.
    let result = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            info,
            ptr::null_mut(),
            ptr::null_mut(),
            acl.0.cast::<ACL>(),
            ptr::null(),
        )
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}
