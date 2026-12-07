// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Windows: keep what the node holds to the account running it.
//!
//! Unix creates the node's private files with mode 0600 and its peer socket
//! with 0600. Windows has no mode bits: a file takes the access list of its
//! folder, and a data directory outside the user's profile (`D:\Oikome`)
//! lets every account on the computer read it. So the node's `.oikome`
//! folder gets an access list of its own (the account and the system only),
//! which everything inside inherits, and its named pipe gets one letting in
//! the account alone.

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, ACL,
    DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    SECURITY_ATTRIBUTES, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `text` as a null-terminated UTF-16 string.
fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// The SID of the account running this process, as `S-1-5-21-…`.
pub fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: GetCurrentProcess returns a pseudo handle that needs no
    // closing; `token` receives a handle closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let sid = (|| {
        let mut length = 0_u32;
        // SAFETY: a null buffer of length 0 only asks for the length.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut length) };
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        // u64s keep the buffer aligned for TOKEN_USER.
        let mut buffer = vec![0_u64; (length as usize).div_ceil(8)];
        // SAFETY: `buffer` holds at least `length` bytes.
        if unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                length,
                &mut length,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call above filled `buffer` with a TOKEN_USER.
        let user = unsafe { &*(buffer.as_ptr().cast::<TOKEN_USER>()) };
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: the SID points into `buffer`, alive for the call; `text`
        // receives a string freed with LocalFree below.
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `text` is a null-terminated string from the call above.
        let sid = unsafe {
            let length = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
        };
        // SAFETY: `text` was allocated by ConvertSidToStringSidW.
        unsafe { LocalFree(text as HLOCAL) };
        Ok(sid)
    })();
    // SAFETY: `token` was opened above.
    unsafe { CloseHandle(token) };
    sid
}

/// A security descriptor made from an SDDL string, freed when dropped.
pub struct Descriptor {
    descriptor: PSECURITY_DESCRIPTOR,
    attributes: SECURITY_ATTRIBUTES,
}

// SAFETY: the descriptor is a private, immutable allocation of this value.
unsafe impl Send for Descriptor {}
// SAFETY: as above; nothing mutates it through a shared reference.
unsafe impl Sync for Descriptor {}

impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Self> {
        let sddl = wide(sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is null-terminated; `descriptor` receives an
        // allocation freed with LocalFree in Drop.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            descriptor,
            attributes: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            },
        })
    }

    /// Full access for the account running this process, no one else: for
    /// a named pipe.
    pub fn current_user_only() -> io::Result<Self> {
        Self::from_sddl(&format!("D:P(A;;GA;;;{})", current_user_sid()?))
    }

    /// Full access for the account running this process and the system,
    /// inherited by everything inside: for a folder.
    pub fn private_folder() -> io::Result<Self> {
        Self::from_sddl(&format!(
            "D:P(A;OICI;FA;;;{})(A;OICI;FA;;;SY)",
            current_user_sid()?
        ))
    }

    /// The `SECURITY_ATTRIBUTES` to create an object with, valid while this
    /// value lives.
    pub fn attributes(&mut self) -> *mut c_void {
        (&raw mut self.attributes).cast()
    }

    fn dacl(&self) -> io::Result<*mut ACL> {
        let mut present = 0;
        let mut defaulted = 0;
        let mut dacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: `self.descriptor` is a valid descriptor; the out pointers
        // are locals.
        if unsafe {
            GetSecurityDescriptorDacl(self.descriptor, &mut present, &mut dacl, &mut defaulted)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(dacl)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.descriptor as HLOCAL) };
    }
}

/// Whether the folder at `path` already has an access list of its own
/// rather than its parent's.
fn is_protected(path: &[u16]) -> io::Result<bool> {
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `path` is null-terminated; `descriptor` receives an
    // allocation freed below. The other out pointers are not asked for.
    let error = unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    let mut control = 0_u16;
    let mut revision = 0_u32;
    // SAFETY: `descriptor` came from the call above.
    let read = unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) };
    // SAFETY: allocated by GetNamedSecurityInfoW.
    unsafe { LocalFree(descriptor as HLOCAL) };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(control & SE_DACL_PROTECTED != 0)
}

/// Give the folder at `path` an access list of its own: the account running
/// this process and the system, inherited by everything inside. A folder
/// that already has one is left as it is, so this is cheap to repeat. File
/// systems without access lists (FAT on a memory stick) return an error.
pub fn protect_folder(path: &Path) -> io::Result<()> {
    let name = wide(path);
    if is_protected(&name)? {
        return Ok(());
    }
    let descriptor = Descriptor::private_folder()?;
    let dacl = descriptor.dacl()?;
    // SAFETY: `name` is null-terminated and `dacl` lives in `descriptor`
    // for the call; owner, group and system list are left unchanged.
    let error = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_protected_folder_keeps_its_own_access_list() {
        let dir = std::env::temp_dir().join(format!("oikome-owner-only-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inside")).unwrap();
        assert!(current_user_sid().unwrap().starts_with("S-1-"));
        protect_folder(&dir).unwrap();
        assert!(is_protected(&wide(&dir)).unwrap());
        // Again, as every start of the node does: nothing changes.
        protect_folder(&dir).unwrap();
        std::fs::write(dir.join("inside").join("file"), b"private").unwrap();
        assert_eq!(
            std::fs::read(dir.join("inside").join("file")).unwrap(),
            b"private"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
