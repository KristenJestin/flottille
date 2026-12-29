//! What the modules share of Windows' own calls: handles, wide strings, and the user a process
//! runs as, by its SID (`S-1-5-21-…`).

use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The handle a call just gave, or why it gave none.
pub fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call gave this handle to its caller, who hands it here and keeps no copy.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

pub fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle()
}

/// `path` as the calls of Windows take one: UTF-16, ended by a zero.
pub fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    wide.push(0);
    Ok(wide)
}

/// What Windows allocated for its caller, given back once read.
pub struct Local(pub *mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: allocated by the call that filled it, and freed here only.
        unsafe { LocalFree(self.0) };
    }
}

/// The SID as Windows writes it (`S-1-5-18`).
///
/// # Safety
/// `sid` points to a valid SID.
pub unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = std::ptr::null_mut();
    // SAFETY: `sid` is valid, as the caller says; `text` is filled with a string to free.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let freed = Local(text.cast());
    // SAFETY: Windows ended the string with a zero.
    let length = (0..)
        .take_while(|&at| unsafe { *text.add(at) } != 0)
        .count();
    // SAFETY: read up to its end, before it is freed.
    let said = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
    drop(freed);
    Ok(said)
}

/// The user this process runs as.
pub fn user() -> io::Result<String> {
    // SAFETY: a constant that names this process, never closed.
    user_of(unsafe { GetCurrentProcess() })
}

/// The user the process of `handle` runs as.
pub fn user_of(process: HANDLE) -> io::Result<String> {
    let mut token = std::ptr::null_mut();
    // SAFETY: the process is open; the token it gives is owned at once.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = owned(token)?;
    // A user's SID is 68 bytes at most, after its TOKEN_USER; in words, for its alignment.
    let mut user = [0usize; 32];
    let mut length = 0;
    // SAFETY: the buffer is of the size given and aligned for a TOKEN_USER.
    let read = unsafe {
        GetTokenInformation(
            raw(&token),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &mut length,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Windows wrote a TOKEN_USER there, whose SID is in the same buffer.
    unsafe { sid_text((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}
