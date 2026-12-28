//! Platform-specific security helpers.
//!
//! Currently implements Windows DACL restriction so that a file is only
//! accessible by the user running the current process.

use std::path::Path;

#[cfg(windows)]
pub use dacl::restrict_file_to_current_user;

#[cfg(windows)]
mod dacl {
    use super::Path;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{Owned, PCWSTR};
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::{
        AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl, IsValidSid,
        TokenUser, ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows::Win32::System::Memory::{LocalAlloc, LPTR};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn current_user() -> io::Result<Owned<HLOCAL>> {
        let mut handle = HANDLE::default();
        let mut length = 0;
        // SAFETY: the pseudo-handle is borrowed. OpenProcessToken returns a
        // separate owned handle. The null-buffer query only writes length.
        let token = unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle)?;
            let token = Owned::new(handle);
            if let Err(error) = GetTokenInformation(*token, TokenUser, None, 0, &mut length) {
                if error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() {
                    return Err(error.into());
                }
            }
            token
        };
        if (length as usize) < size_of::<TOKEN_USER>() {
            return Err(io::Error::other("invalid token user size"));
        }
        // SAFETY: LocalAlloc returns aligned memory owned by this scope. The
        // allocation is exactly the size reported by the token query.
        unsafe {
            let user = Owned::new(LocalAlloc(LPTR, length as usize)?);
            GetTokenInformation(*token, TokenUser, Some(user.0), length, &mut length)?;
            Ok(user)
        }
    }

    fn user_acl() -> io::Result<Owned<HLOCAL>> {
        let user = current_user()?;
        // SAFETY: the TOKEN_USER and its SID remain in the owned buffer until
        // AddAccessAllowedAce has copied the validated SID into the ACL.
        unsafe {
            let sid: PSID = (*user.0.cast::<TOKEN_USER>()).User.Sid;
            if !IsValidSid(sid).as_bool() {
                return Err(io::Error::other("current user SID is invalid"));
            }
            let length = size_of::<ACL>()
                + std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart)
                + GetLengthSid(sid) as usize;
            let memory = Owned::new(LocalAlloc(LPTR, length)?);
            let acl = memory.0.cast::<ACL>();
            InitializeAcl(acl, length as u32, ACL_REVISION)?;
            AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS.0, sid)?;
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
        // SAFETY: the NUL-terminated path and initialized ACL live for the entire call.
        let result = unsafe {
            SetNamedSecurityInfoW(
                PCWSTR(wide.as_ptr()),
                SE_FILE_OBJECT,
                info,
                None,
                None,
                Some(acl.0.cast::<ACL>()),
                None,
            )
        };
        if result.0 == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(result.0 as i32))
        }
    }
}

#[cfg(not(windows))]
pub fn restrict_file_to_current_user(_path: &Path) -> std::io::Result<()> {
    // ACLs are platform-specific; on non-Windows the caller should rely on
    // filesystem permissions or sandboxing.
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/platform_security.rs"]
mod tests;
