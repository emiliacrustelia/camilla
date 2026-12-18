//! Windows: the single-instance named pipe, owner-only by an explicit DACL
//! and closed to remote clients, whose clients refuse a server run by another
//! OS user (04 M1, T13.1, T13.2); folders made private by an owner-only DACL
//! (04 M1, M2, T5.5); and the network-drive check (phase 14 decision N).
//! Process hardening does nothing here yet.

// Security descriptors, tokens, the pipe server's process id and the
// drive-type query are Win32 calls with no safe wrapper. Each block is
// minimal and has a `// SAFETY:` comment (.claude/rules/rust.md).
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString, c_void};
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_SUCCESS, HANDLE, LocalFree,
    WIN32_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetTokenInformation,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{Hardened, Incoming};

pub(crate) type ServerStream = NamedPipeServer;

/// `GetDriveTypeW`'s value for a network drive (`DRIVE_REMOTE`, WinBase.h).
/// Its windows-sys feature, `Win32_System_WindowsProgramming`, isn't enabled.
const DRIVE_REMOTE: u32 = 4;

/// `ACCESS_ALLOWED_ACE_TYPE` (winnt.h). Its windows-sys feature,
/// `Win32_System_SystemServices`, isn't enabled.
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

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

/// A status code from the security functions, which return their error
/// instead of setting the thread's last error.
fn win32(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

/// The pipe name for `run`, from its canonical path (phase 14 decision C).
fn pipe_name(run: &Path) -> io::Result<OsString> {
    let canonical = fs::canonicalize(run)?;
    let bytes: Vec<u8> = canonical
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect();
    Ok(super::pipe_name_for(&bytes).into())
}

/// Makes `run` private (04 M1, T5.5). Without it, `run` would inherit its
/// parent's ACL: under `C:\`, that lets other users read it.
pub(crate) fn prepare(run: &Path) -> io::Result<()> {
    make_private_dir(run)
}

/// A kernel handle this module opened, closed on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed only
        // here, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The access token of `process`, for reading its user.
fn process_token(process: HANDLE) -> io::Result<Owned> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: `process` is a process handle (or the current-process
    // pseudo-handle) that stays open for the call. OpenProcessToken writes a
    // new handle to `token` only on success; `Owned` closes it.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Owned(token))
}

/// A token's user SID, kept in the TOKEN_USER buffer that holds it. `usize`
/// units keep the TOKEN_USER (which holds a pointer) aligned.
struct UserSid(Vec<usize>);

impl UserSid {
    fn of(token: &Owned) -> io::Result<Self> {
        let mut len: u32 = 0;
        // SAFETY: a null buffer of length 0 only asks for the size, which the
        // call writes to `len`. It "fails" with ERROR_INSUFFICIENT_BUFFER.
        unsafe { GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut len) };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
        // SAFETY: `buf` is writable for at least `len` bytes, the length
        // passed, and outlives the call.
        if unsafe {
            GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(buf))
    }

    /// The user of this process.
    fn current() -> io::Result<Self> {
        // SAFETY: GetCurrentProcess has no preconditions and returns a
        // pseudo-handle that needs no closing.
        let process = unsafe { GetCurrentProcess() };
        Self::of(&process_token(process)?)
    }

    /// The SID. It points into `self`, so it's valid while `self` lives.
    fn psid(&self) -> PSID {
        // SAFETY: `of` filled the buffer with an aligned TOKEN_USER, whose SID
        // points into the same buffer.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn same_as(&self, other: &Self) -> bool {
        // SAFETY: both SIDs are valid, in buffers that outlive the call.
        unsafe { EqualSid(self.psid(), other.psid()) != 0 }
    }

    /// The SID as text (`S-1-5-21-…`), for SDDL.
    fn to_text(&self) -> io::Result<String> {
        let mut text: *mut u16 = ptr::null_mut();
        // SAFETY: the SID is valid (see `psid`). On success the call stores a
        // LocalAlloc'd, NUL-terminated string in `text`, freed below.
        if unsafe { ConvertSidToStringSidW(self.psid(), &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `text` is the NUL-terminated string just returned: read up
        // to its NUL, copy it, then free it once.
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
}

/// A security descriptor made from SDDL: LocalAlloc'd, never written after
/// creation, freed on drop.
#[derive(Debug)]
struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: only this value owns and frees the descriptor, and it is never
// written after creation; Windows reads it from any thread.
unsafe impl Send for Descriptor {}

impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Self> {
        let sddl = wide_nul(OsStr::new(sddl))?;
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

    /// The descriptor's DACL. It points into `self`, so it's valid while
    /// `self` lives.
    fn dacl(&self) -> io::Result<*const ACL> {
        let (mut present, mut defaulted) = (0, 0);
        let mut dacl: *mut ACL = ptr::null_mut();
        // SAFETY: the descriptor is valid while `self` lives. The call writes
        // the three outputs; the DACL pointer points into the descriptor.
        if unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        if present == 0 || dacl.is_null() {
            return Err(io::Error::other("the security descriptor has no DACL"));
        }
        Ok(dacl)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the pointer came from
        // ConvertStringSecurityDescriptorToSecurityDescriptorW and is freed
        // only here, once.
        unsafe { LocalFree(self.0) };
    }
}

/// An object's owner and DACL as Windows reports them, pointing into the
/// LocalAlloc'd descriptor that holds them, which is freed on drop.
struct Security {
    descriptor: PSECURITY_DESCRIPTOR,
    owner: PSID,
    dacl: *mut ACL,
}

impl Security {
    fn empty() -> Self {
        Self {
            descriptor: ptr::null_mut(),
            owner: ptr::null_mut(),
            dacl: ptr::null_mut(),
        }
    }

    /// The owner and DACL of the file or folder at `path`.
    fn of_path(path: &Path) -> io::Result<Self> {
        let wide = wide_nul(path.as_os_str())?;
        let mut security = Self::empty();
        // SAFETY: `wide` is NUL-terminated. On success the call stores the
        // descriptor (freed by `Drop`) and the owner and DACL pointers, which
        // point into it; the group and SACL outputs are null (not asked for).
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut security.owner,
                ptr::null_mut(),
                &mut security.dacl,
                ptr::null_mut(),
                &mut security.descriptor,
            )
        };
        win32(status)?;
        Ok(security)
    }

    fn owned_by(&self, user: &UserSid) -> bool {
        // SAFETY: a non-null owner points into the descriptor, which lives as
        // long as `self`; the user's SID lives in its buffer.
        !self.owner.is_null() && unsafe { EqualSid(user.psid(), self.owner) } != 0
    }

    /// Whether the DACL is protected: no entries inherited from the parent.
    fn dacl_is_protected(&self) -> io::Result<bool> {
        let (mut control, mut revision) = (0u16, 0u32);
        // SAFETY: the descriptor lives as long as `self`; the call writes two
        // integers.
        if unsafe { GetSecurityDescriptorControl(self.descriptor, &mut control, &mut revision) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(control & SE_DACL_PROTECTED != 0)
    }

    /// Whether the DACL has exactly one entry, and it allows `user`. A null
    /// DACL (everyone allowed everything) doesn't.
    fn only_entry_allows(&self, user: &UserSid) -> io::Result<bool> {
        if self.dacl.is_null() {
            return Ok(false);
        }
        // SAFETY: the DACL points into the descriptor, which lives as long as
        // `self`.
        if unsafe { (*self.dacl).AceCount } != 1 {
            return Ok(false);
        }
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: the DACL has an entry at index 0; the call stores a pointer
        // to it, inside the DACL.
        if unsafe { GetAce(self.dacl, 0, &mut ace) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: every entry starts with an ACE_HEADER. The SID is read only
        // for an access-allowed entry, which has ACCESS_ALLOWED_ACE's layout
        // with its SID starting at `SidStart`, inside the DACL.
        let allows = unsafe {
            (*ace).Header.AceType == ACCESS_ALLOWED_ACE_TYPE
                && EqualSid(user.psid(), (&raw mut (*ace).SidStart).cast()) != 0
        };
        Ok(allows)
    }

    /// Owner-only: a protected DACL whose only entry allows `user`.
    fn dacl_is_owner_only(&self, user: &UserSid) -> io::Result<bool> {
        Ok(self.dacl_is_protected()? && self.only_entry_allows(user)?)
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: the descriptor is null (LocalFree ignores it) or the one the
        // call allocated, freed only here, once.
        unsafe { LocalFree(self.descriptor) };
    }
}

/// Makes `path` private: the current user owns it, and its protected DACL
/// has one entry, full access for the current user, inherited by files (OI)
/// and folders (CI) made inside (04 M1, M2, T5.5). Specific rights (`FA`),
/// not generic ones, so Windows stores the entry as it is.
pub(crate) fn make_private_dir(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(super::symlink_refused(path));
    }
    fs::create_dir_all(path)?;
    let me = UserSid::current()?;
    let descriptor = Descriptor::from_sddl(&format!("D:P(A;OICI;FA;;;{})", me.to_text()?))?;
    let dacl = descriptor.dacl()?;
    let wide = wide_nul(path.as_os_str())?;
    // SAFETY: `wide` is NUL-terminated, and the owner SID (in `me`) and the
    // DACL (in `descriptor`) outlive the call. The group and SACL are null:
    // left as they are.
    let status = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION
                | DACL_SECURITY_INFORMATION
                | PROTECTED_DACL_SECURITY_INFORMATION,
            me.psid(),
            ptr::null_mut(),
            dacl,
            ptr::null(),
        )
    };
    win32(status).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("can't make {} private to this user: {e}", path.display()),
        )
    })
}

/// Whether `path` is a folder that the current user owns, with a protected
/// DACL whose only entry allows the current user.
pub(crate) fn dir_is_private(path: &Path) -> io::Result<bool> {
    if !fs::metadata(path)?.is_dir() {
        return Ok(false);
    }
    let me = UserSid::current()?;
    let security = Security::of_path(path)?;
    Ok(security.owned_by(&me) && security.dacl_is_owner_only(&me)?)
}

/// One pipe instance: owner-only, byte mode, local clients only
/// (`PIPE_REJECT_REMOTE_CLIENTS`). `first` adds
/// `FILE_FLAG_FIRST_PIPE_INSTANCE`, which fails if any process, another
/// user's included, already made a pipe with this name.
fn create(name: &OsStr, access: &Descriptor, first: bool) -> io::Result<NamedPipeServer> {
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
    access: Descriptor,
    next: NamedPipeServer,
}

/// Creates the first instance of `\\.\pipe\camilla-<hash>`, with a
/// protected DACL whose one entry allows the current user (Windows' default
/// pipe DACL lets Everyone read). Call it only while holding the instance
/// lock.
pub(crate) fn bind(run: &Path) -> io::Result<Listener> {
    let name = pipe_name(run)?;
    let access =
        Descriptor::from_sddl(&format!("D:P(A;;GA;;;{})", UserSid::current()?.to_text()?))?;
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

/// The user that the pipe's server process runs as.
fn server_user(pipe: &NamedPipeClient) -> io::Result<UserSid> {
    let mut pid: u32 = 0;
    // SAFETY: the handle is the open client end of the pipe, borrowed for
    // the call; the call writes `pid`.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcess takes plain values and returns a new handle, or
    // null on failure; `Owned` closes it.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    let process = Owned(process);
    UserSid::of(&process_token(process.0)?)
}

/// Opens the pipe, trying again while every instance is busy (the caller
/// bounds the wait), and refuses a server that runs as another OS user: a
/// squatter on the predictable name could otherwise answer `Boot` with a path
/// of its choosing (04 M1, T13.1). Tokio's client asks for
/// `SECURITY_IDENTIFICATION`, so the server can't impersonate the client.
pub(crate) async fn connect(run: &Path) -> io::Result<NamedPipeClient> {
    let name = pipe_name(run)?;
    loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => {
                let server = server_user(&client).map_err(|e| {
                    io::Error::new(
                        e.kind(),
                        format!("can't tell which OS user runs the instance's pipe: {e}"),
                    )
                })?;
                if !server.same_as(&UserSid::current()?) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "the instance's pipe is served by another OS user",
                    ));
                }
                return Ok(client);
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {}
            Err(e) => return Err(e),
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
    fs::metadata(&path)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};

    /// The owner and DACL of the object behind an open handle.
    fn security_of(handle: HANDLE) -> Security {
        let mut security = Security::empty();
        // SAFETY: `handle` is open (with READ_CONTROL) for the call. On
        // success the call stores the descriptor (freed by `Drop`) and the
        // owner and DACL pointers into it.
        let status = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut security.owner,
                ptr::null_mut(),
                &mut security.dacl,
                ptr::null_mut(),
                &mut security.descriptor,
            )
        };
        win32(status).unwrap();
        security
    }

    /// Fails if the pipe is created without its security attributes: the
    /// default DACL has several entries (SYSTEM, Administrators, Everyone).
    #[tokio::test]
    async fn m1_pipe_dacl_allows_only_the_current_user() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        prepare(&run).unwrap();
        let _listener = bind(&run).unwrap();
        // `connect` also checks that the server runs as this user.
        let client = connect(&run).await.unwrap();
        let me = UserSid::current().unwrap();
        let security = security_of(client.as_raw_handle());
        assert!(security.dacl_is_protected().unwrap());
        assert!(security.only_entry_allows(&me).unwrap());
    }

    #[test]
    fn m1_run_folder_dacl_allows_only_the_current_user() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        fs::create_dir(&run).unwrap();
        assert!(
            !dir_is_private(&run).unwrap(),
            "a new folder inherits its parent's entries"
        );
        prepare(&run).unwrap();
        let me = UserSid::current().unwrap();
        let security = Security::of_path(&run).unwrap();
        assert!(security.owned_by(&me));
        assert!(security.dacl_is_protected().unwrap());
        assert!(security.only_entry_allows(&me).unwrap());
        assert!(dir_is_private(&run).unwrap());

        // A file made inside (a boot file, say) inherits the one entry.
        let file = run.join("boot-0123456789abcdef.html");
        fs::write(&file, b"x").unwrap();
        assert!(
            Security::of_path(&file)
                .unwrap()
                .only_entry_allows(&me)
                .unwrap()
        );
    }
}
