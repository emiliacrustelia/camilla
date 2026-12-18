//! Windows: the single-instance named pipe, owner-only by an explicit DACL
//! and closed to remote clients (04 M1, T13.1, T13.2), and the
//! network-drive check (phase 14 decision N). Process hardening does nothing
//! here yet.

// The pipe's security descriptor and the drive-type query are Win32 calls
// with no safe wrapper. Each block is minimal and has a `// SAFETY:` comment
// (.claude/rules/rust.md).
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, HANDLE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{Hardened, Incoming};

pub(crate) type ServerStream = NamedPipeServer;

/// `GetDriveTypeW`'s value for a network drive (`DRIVE_REMOTE`, WinBase.h).
/// Its windows-sys feature, `Win32_System_WindowsProgramming`, isn't enabled.
const DRIVE_REMOTE: u32 = 4;

/// How long a client waits before trying a busy pipe again.
const PIPE_BUSY_RETRY: Duration = Duration::from_millis(50);

/// `s` as UTF-16 with a terminating NUL, refusing an embedded one.
fn wide_nul(s: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = s.encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path contains a NUL character",
        ));
    }
    wide.push(0);
    Ok(wide)
}

/// The pipe name for `run`, from its canonical path (phase 14 decision C).
fn pipe_name(run: &Path) -> io::Result<OsString> {
    let canonical = std::fs::canonicalize(run)?;
    let bytes: Vec<u8> = canonical
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect();
    Ok(super::pipe_name_for(&bytes).into())
}

/// Creates `run`. Windows has no mode bits; a data folder under the user's
/// profile inherits the profile's owner-only ACL.
pub(crate) fn prepare(run: &Path) -> io::Result<()> {
    std::fs::create_dir_all(run)
}

/// A process token handle, closed on drop.
struct Token(HANDLE);

impl Token {
    fn current() -> io::Result<Self> {
        let mut handle: HANDLE = ptr::null_mut();
        // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no
        // closing. OpenProcessToken writes a new handle to `handle` only on
        // success; `Drop` closes it.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcessToken and is closed only
        // here, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The current user's SID as text (`S-1-5-21-…`).
fn current_user_sid() -> io::Result<String> {
    let token = Token::current()?;
    let mut len: u32 = 0;
    // SAFETY: a null buffer of length 0 only asks for the size, which the
    // call writes to `len`. It "fails" with ERROR_INSUFFICIENT_BUFFER.
    unsafe { GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut len) };
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    // `usize` units keep the TOKEN_USER (which holds a pointer) aligned.
    let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    // SAFETY: `buf` is writable for at least `len` bytes, the length passed,
    // and outlives the call.
    if unsafe { GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success `buf` starts with an aligned TOKEN_USER whose SID
    // points into `buf`, which lives until the end of this function.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: `sid` is valid (above). On success the call stores a
    // LocalAlloc'd, NUL-terminated string in `text`, freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `text` is the NUL-terminated string just returned: read up to
    // its NUL, copy it, then free it once.
    let units = unsafe {
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let units = std::slice::from_raw_parts(text, n).to_vec();
        LocalFree(text.cast());
        units
    };
    String::from_utf16(&units)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the user SID is not text"))
}

/// A security descriptor whose protected DACL grants the current user, and
/// no one else, access to the pipe (04 M1). Without it, a pipe's default
/// DACL lets Everyone read.
#[derive(Debug)]
struct OwnerOnly(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is a LocalAlloc'd block that only this value owns
// and frees, never written after creation; Windows reads it from any thread.
unsafe impl Send for OwnerOnly {}

impl OwnerOnly {
    fn new() -> io::Result<Self> {
        let sddl = format!("D:P(A;;GA;;;{})", current_user_sid()?);
        let sddl = wide_nul(OsStr::new(&sddl))?;
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated. On success the call stores a
        // LocalAlloc'd descriptor in `descriptor`, which `Drop` frees.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for OwnerOnly {
    fn drop(&mut self) {
        // SAFETY: the pointer came from
        // ConvertStringSecurityDescriptorToSecurityDescriptorW and is freed
        // only here, once.
        unsafe { LocalFree(self.0) };
    }
}

/// One pipe instance: owner-only, byte mode, local clients only
/// (`PIPE_REJECT_REMOTE_CLIENTS`). `first` adds
/// `FILE_FLAG_FIRST_PIPE_INSTANCE`, which fails if any process, another
/// user's included, already made a pipe with this name.
fn create(name: &OsStr, access: &OwnerOnly, first: bool) -> io::Result<NamedPipeServer> {
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: access.0,
        bInheritHandle: 0,
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .pipe_mode(PipeMode::Byte)
        .access_inbound(true)
        .access_outbound(true);
    // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES that outlives the
    // call, and its descriptor stays alive while `access` is borrowed.
    let created = unsafe {
        options.create_with_security_attributes_raw(name, ptr::from_mut(&mut attributes).cast())
    };
    created.map_err(|e| {
        if first && e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
            io::Error::new(
                io::ErrorKind::AddrInUse,
                "another process already holds this data folder's pipe",
            )
        } else {
            e
        }
    })
}

/// The pipe server. One instance always waits for the next client.
#[derive(Debug)]
pub(crate) struct Listener {
    name: OsString,
    access: OwnerOnly,
    next: NamedPipeServer,
}

/// Creates the first instance of `\\.\pipe\camilla-<hash>`. Call it only
/// while holding the instance lock.
pub(crate) fn bind(run: &Path) -> io::Result<Listener> {
    let name = pipe_name(run)?;
    let access = OwnerOnly::new()?;
    let next = create(&name, &access, true)?;
    Ok(Listener { name, access, next })
}

impl Listener {
    /// Waits for a client on the waiting instance and puts a fresh one in its
    /// place first, so the name never goes missing. The DACL admits only the
    /// current user, so every peer is the owner (04 M1).
    pub(crate) async fn accept(&mut self) -> io::Result<Incoming> {
        let connected = self.next.connect().await;
        let fresh = create(&self.name, &self.access, false)?;
        let stream = std::mem::replace(&mut self.next, fresh);
        connected?;
        Ok(Incoming {
            stream,
            stranger: None,
        })
    }
}

/// Opens the pipe, trying again while every instance is busy (the caller
/// bounds the wait). Tokio's client asks for `SECURITY_IDENTIFICATION`, so
/// the server can't impersonate the client.
pub(crate) async fn connect(run: &Path) -> io::Result<NamedPipeClient> {
    let name = pipe_name(run)?;
    loop {
        match ClientOptions::new().open(&name) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {}
            other => return other,
        }
        tokio::time::sleep(PIPE_BUSY_RETRY).await;
    }
}

/// Nothing yet on Windows (no core-dump or dumpable switch is set).
pub(crate) fn harden_process() -> io::Result<Hardened> {
    Ok(Hardened::default())
}

pub(crate) fn shared_filesystem(path: &Path) -> io::Result<Option<&'static str>> {
    let path = std::path::absolute(path)?;
    std::fs::metadata(&path)?;
    let wide = wide_nul(path.as_os_str())?;
    // A volume root is at most the path plus a trailing backslash.
    let mut root = vec![0u16; wide.len().max(260) + 1];
    let capacity = u32::try_from(root.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the path is too long"))?;
    // SAFETY: `wide` is NUL-terminated, and `root` is writable for
    // `capacity` UTF-16 units, the length passed.
    if unsafe { GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), capacity) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: GetVolumePathNameW succeeded, so `root` holds a NUL-terminated
    // volume root.
    let drive = unsafe { GetDriveTypeW(root.as_ptr()) };
    Ok((drive == DRIVE_REMOTE).then_some("network"))
}
