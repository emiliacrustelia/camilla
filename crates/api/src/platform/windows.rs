//! Windows: the single-instance named pipe, owner-only by an explicit DACL
//! and closed to remote clients, whose clients refuse a pipe that another OS
//! user serves or owns (04 M1, T13.1, T13.2); folders made private by an
//! owner-only DACL, set through a handle that refuses links (04 M1, M2,
//! T5.5); and the network-drive check (phase 14 decision N). Process
//! hardening does nothing here yet.

// Security descriptors, tokens, the pipe server's process id and the
// volume queries are Win32 calls with no safe wrapper. Each block is minimal
// and has a `// SAFETY:` comment (.claude/rules/rust.md).
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString, c_void};
use std::fs;
use std::io;
use std::marker::PhantomData;
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle};
use std::path::Path;
use std::ptr;
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_PIPE_BUSY,
    ERROR_SUCCESS, HANDLE, LocalFree, WIN32_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, GetNamedSecurityInfoW, GetSecurityInfo, SDDL_REVISION_1,
    SE_FILE_OBJECT, SE_KERNEL_OBJECT, SE_OBJECT_TYPE, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION,
    EqualSid, GetAce, GetLengthSid, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
    GetTokenInformation, INHERITED_ACE, IsValidSid, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
    SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_INFORMATION_CLASS,
    TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenElevationType,
    TokenElevationTypeFull, TokenOwner, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetVolumeInformationByHandleW, GetVolumePathNameW, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{Hardened, Incoming, Privilege};

pub(crate) type ServerStream = NamedPipeServer;

/// `GetDriveTypeW`'s value for a network drive (`DRIVE_REMOTE`, WinBase.h).
/// Its windows-sys feature, `Win32_System_WindowsProgramming`, isn't enabled.
const DRIVE_REMOTE: u32 = 4;

/// `ACCESS_ALLOWED_ACE_TYPE` and `ACCESS_DENIED_ACE_TYPE` (winnt.h). Their
/// windows-sys feature, `Win32_System_SystemServices`, isn't enabled.
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_DENIED_ACE_TYPE: u8 = 1;

/// The entry flag `INHERITED_ACE`: the entry came from the parent.
const INHERITED: u8 = INHERITED_ACE as u8;

/// LocalSystem.
const LOCAL_SYSTEM: &str = "S-1-5-18";

/// The reparse points refused where camilla keeps data. Every kind is
/// refused: failing closed is safer than telling the harmless kinds from the
/// links.
const REPARSE_KINDS: &str =
    "a link, junction, cloud-sync placeholder, or compressed or deduplicated file";

/// The volume flag `FILE_PERSISTENT_ACLS` (winnt.h): the file system keeps
/// ACLs (NTFS does; FAT and exFAT don't). Its windows-sys feature,
/// `Win32_System_SystemServices`, isn't enabled.
const FILE_PERSISTENT_ACLS: u32 = 0x8;

/// BUILTIN\Administrators.
const ADMINISTRATORS: &str = "S-1-5-32-544";

/// The flags of the private folder's one entry: inherited by the files (OI)
/// and folders (CI) made inside.
const INHERITED_BY_ALL: u8 = (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8;

/// Where an access-allowed entry's SID starts: after the 4-byte header and
/// the 4-byte mask.
const ACE_SID_OFFSET: usize = offset_of!(ACCESS_ALLOWED_ACE, SidStart);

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

/// A fixed-size value of an access token, which [`token_value`] reads.
///
/// # Safety
///
/// `Self` holds only integers, so any bytes the OS writes are a valid value,
/// and it is exactly the structure `GetTokenInformation` writes for `CLASS`.
unsafe trait TokenFixed: Copy {
    /// The information class that returns `Self`.
    const CLASS: TOKEN_INFORMATION_CLASS;
    /// A value to start from.
    const ZERO: Self;
}

// SAFETY: TOKEN_ELEVATION is one u32 field (`TokenIsElevated`), the
// structure TokenElevation returns.
unsafe impl TokenFixed for TOKEN_ELEVATION {
    const CLASS: TOKEN_INFORMATION_CLASS = TokenElevation;
    const ZERO: Self = TOKEN_ELEVATION { TokenIsElevated: 0 };
}

/// `TOKEN_ELEVATION_TYPE` (an i32) as a type of its own, so that its class
/// follows from the type.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct ElevationType(TOKEN_ELEVATION_TYPE);

// SAFETY: one i32, the TOKEN_ELEVATION_TYPE that TokenElevationType
// returns; `repr(transparent)` gives it the same layout.
unsafe impl TokenFixed for ElevationType {
    const CLASS: TOKEN_INFORMATION_CLASS = TokenElevationType;
    const ZERO: Self = Self(0);
}

/// Reads one fixed-size value of an access token. An answer of any other
/// length is an error.
fn token_value<T: TokenFixed>(token: &Owned) -> io::Result<T> {
    let size = u32::try_from(size_of::<T>()).map_err(io::Error::other)?;
    let mut value = T::ZERO;
    let mut len: u32 = 0;
    // SAFETY: `value` is writable for `size` bytes, the length passed, and
    // alive for the call; GetTokenInformation writes at most that many, and
    // any bytes are a valid `T` ([`TokenFixed`]). `len` is a u32 to write
    // the length to.
    if unsafe { GetTokenInformation(token.0, T::CLASS, (&raw mut value).cast(), size, &mut len) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    if len != size {
        return Err(io::Error::other(format!(
            "the token answered {len} bytes, not {size}"
        )));
    }
    Ok(value)
}

/// See [`super::privilege`]: `TokenElevation` says whether the token is
/// elevated; `TokenElevationType` `Full` says a linked limited token exists,
/// so an ordinary run was at hand and the user chose to elevate.
pub(crate) fn privilege() -> io::Result<Privilege> {
    // SAFETY: GetCurrentProcess has no preconditions and returns a
    // pseudo-handle that needs no closing.
    let token = process_token(unsafe { GetCurrentProcess() })?;
    let elevation: TOKEN_ELEVATION = token_value(&token)?;
    if elevation.TokenIsElevated == 0 {
        return Ok(Privilege::Normal);
    }
    let ElevationType(kind) = token_value(&token)?;
    Ok(if kind == TokenElevationTypeFull {
        Privilege::ElevatedByChoice
    } else {
        Privilege::Elevated
    })
}

/// A SID this module holds or borrows.
///
/// # Safety
///
/// `psid` returns a valid SID that stays valid, and unchanged, while `self`
/// is borrowed.
unsafe trait Sid {
    fn psid(&self) -> PSID;
}

/// Whether two SIDs are the same.
fn same_sid(a: &dyn Sid, b: &dyn Sid) -> bool {
    // SAFETY: by the `Sid` contract, both SIDs are valid while borrowed,
    // which covers the call.
    unsafe { EqualSid(a.psid(), b.psid()) != 0 }
}

/// The SID as text (`S-1-5-21-…`), for SDDL.
fn sid_text(sid: &dyn Sid) -> io::Result<String> {
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: the SID is valid (`Sid`). On success the call stores a
    // LocalAlloc'd, NUL-terminated string in `text`, freed below.
    if unsafe { ConvertSidToStringSidW(sid.psid(), &mut text) } == 0 {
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
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a SID is not text"))
}

/// Which SID of a token a [`TokenSid`] holds.
#[derive(Clone, Copy)]
enum TokenField {
    /// `TokenUser`: the user the process runs as.
    User,
    /// `TokenOwner`: the default owner of the objects it creates.
    Owner,
}

/// A SID from an access token, kept in the TOKEN_USER or TOKEN_OWNER buffer
/// that holds it. `usize` units keep the structure (which holds a pointer)
/// aligned.
struct TokenSid {
    field: TokenField,
    buf: Vec<usize>,
}

impl TokenSid {
    fn of(token: &Owned, field: TokenField) -> io::Result<Self> {
        let class = match field {
            TokenField::User => TokenUser,
            TokenField::Owner => TokenOwner,
        };
        let mut len: u32 = 0;
        // SAFETY: a null buffer of length 0 only asks for the size, which the
        // call writes to `len`. It "fails" with ERROR_INSUFFICIENT_BUFFER.
        unsafe { GetTokenInformation(token.0, class, ptr::null_mut(), 0, &mut len) };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
        // SAFETY: `buf` is writable for at least `len` bytes, the length
        // passed, and outlives the call.
        if unsafe { GetTokenInformation(token.0, class, buf.as_mut_ptr().cast(), len, &mut len) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { field, buf })
    }
}

// SAFETY: `of` filled `buf` with an aligned TOKEN_USER or TOKEN_OWNER, as
// `field` says, whose SID points into `buf`. The buffer lives, unchanged, as
// long as `self`.
unsafe impl Sid for TokenSid {
    fn psid(&self) -> PSID {
        let info = self.buf.as_ptr();
        // SAFETY: see the impl's comment: `info` holds the structure `field`
        // names.
        unsafe {
            match self.field {
                TokenField::User => (*info.cast::<TOKEN_USER>()).User.Sid,
                TokenField::Owner => (*info.cast::<TOKEN_OWNER>()).Owner,
            }
        }
    }
}

/// A SID parsed from text: LocalAlloc'd, freed on drop.
struct LocalSid(PSID);

impl LocalSid {
    fn parse(text: &str) -> io::Result<Self> {
        let wide = wide_nul(OsStr::new(text))?;
        let mut sid: PSID = ptr::null_mut();
        // SAFETY: `wide` is NUL-terminated. On success the call stores a
        // LocalAlloc'd SID in `sid`, which `Drop` frees.
        if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(sid))
    }
}

// SAFETY: `parse` stored a valid SID, which nothing writes and only `Drop`
// frees.
unsafe impl Sid for LocalSid {
    fn psid(&self) -> PSID {
        self.0
    }
}

impl Drop for LocalSid {
    fn drop(&mut self) {
        // SAFETY: the pointer came from ConvertStringSidToSidW and is freed
        // only here, once.
        unsafe { LocalFree(self.0) };
    }
}

/// The current process's user and default owner, BUILTIN\Administrators and
/// LocalSystem, for the owner rule ([`owner_is_trusted`]) and the entries a
/// private folder may hold.
struct Me {
    user: TokenSid,
    default_owner: TokenSid,
    administrators: LocalSid,
    system: LocalSid,
}

impl Me {
    fn current() -> io::Result<Self> {
        // SAFETY: GetCurrentProcess has no preconditions and returns a
        // pseudo-handle that needs no closing.
        let token = process_token(unsafe { GetCurrentProcess() })?;
        Ok(Self {
            user: TokenSid::of(&token, TokenField::User)?,
            default_owner: TokenSid::of(&token, TokenField::Owner)?,
            administrators: LocalSid::parse(ADMINISTRATORS)?,
            system: LocalSid::parse(LOCAL_SYSTEM)?,
        })
    }

    fn trusts_owner(&self, owner: &dyn Sid) -> bool {
        owner_is_trusted(owner, &self.user, &self.default_owner, &self.administrators)
    }

    /// Whether an allow entry for `sid` may stand in a private folder: the
    /// current user, LocalSystem or BUILTIN\Administrators (T5.5).
    fn may_be_allowed(&self, sid: &dyn Sid) -> bool {
        same_sid(sid, &self.user)
            || same_sid(sid, &self.system)
            || same_sid(sid, &self.administrators)
    }
}

/// The client's decision on a pipe (04 M1, T13.1): its server process runs
/// as the current user (LocalSystem and every other user are refused), and
/// the pipe object's owner passes [`owner_is_trusted`]. A pipe with no
/// owner is refused.
fn pipe_is_ours(server: &dyn Sid, owner: Option<&dyn Sid>, me: &Me) -> bool {
    same_sid(server, &me.user) && owner.is_some_and(|owner| me.trusts_owner(owner))
}

/// The owner rule for private folders and the pipe (04 M1, T5.5, T13.1):
/// the owner must be `user`, or BUILTIN\Administrators when that is the
/// token's default owner (`default_owner`), as in an elevated run, whose new
/// objects Administrators own.
fn owner_is_trusted(
    owner: &dyn Sid,
    user: &dyn Sid,
    default_owner: &dyn Sid,
    administrators: &dyn Sid,
) -> bool {
    same_sid(owner, user)
        || (same_sid(owner, administrators) && same_sid(default_owner, administrators))
}

/// The owner rule for an entry inside a folder that is already private
/// (phase 14 decision 6, option b): the current user, or
/// BUILTIN\Administrators in any run. An elevated run, or an elevated
/// editor or git, may leave entries that Administrators own; a later
/// ordinary run must not refuse them. Another ordinary account can neither
/// create an object owned by Administrators nor set that owner (that needs
/// SeRestorePrivilege), and can add nothing to a private folder. Before a
/// folder is first made private it could move in an existing file that
/// Administrators own, so [`make_private_dir`]'s walks keep
/// [`owner_is_trusted`], as do the folder itself and the pipe.
fn entry_owner_is_trusted(owner: &dyn Sid, user: &dyn Sid, administrators: &dyn Sid) -> bool {
    same_sid(owner, user) || same_sid(owner, administrators)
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

/// A SID inside a [`Security`]'s descriptor: its owner, or the SID of a DACL
/// entry.
struct HeldSid<'a> {
    sid: PSID,
    _security: PhantomData<&'a Security>,
}

// SAFETY: only two places make one. `Security::owner` uses the non-null
// owner pointer that GetSecurityInfo or GetNamedSecurityInfoW returned.
// `Security::entry` uses an entry's SID that IsValidSid accepted and whose
// GetLengthSid lies inside the entry, which lies inside the ACL's AclSize.
// Either way it is a valid SID inside the descriptor, which the lifetime
// keeps alive and nothing writes.
unsafe impl Sid for HeldSid<'_> {
    fn psid(&self) -> PSID {
        self.sid
    }
}

/// One DACL entry, as far as these checks need it.
struct Ace<'a> {
    /// `AceFlags`; 0 (an explicit entry) if the header couldn't be read.
    flags: u8,
    grant: Grant<'a>,
}

/// What a DACL entry does.
enum Grant<'a> {
    /// `ACCESS_ALLOWED_ACE_TYPE`: `mask` for `sid`.
    Allow { mask: u32, sid: HeldSid<'a> },
    /// `ACCESS_DENIED_ACE_TYPE`: a deny lets no one in.
    Deny,
    /// Any other type (object, callback and so on), or an entry that fails a
    /// bounds check: taken as letting someone else in.
    Other,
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

    /// The owner and DACL of the object behind `handle`, which must be open
    /// with `READ_CONTROL`.
    fn of_handle(handle: BorrowedHandle<'_>, kind: SE_OBJECT_TYPE) -> io::Result<Self> {
        let mut security = Self::empty();
        // SAFETY: the borrow keeps `handle` open for the call. On success the
        // call stores the descriptor (freed by `Drop`) and the owner and DACL
        // pointers, which point into it; the group and SACL outputs are null
        // (not asked for).
        let status = unsafe {
            GetSecurityInfo(
                handle.as_raw_handle(),
                kind,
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

    fn owner(&self) -> Option<HeldSid<'_>> {
        (!self.owner.is_null()).then_some(HeldSid {
            sid: self.owner,
            _security: PhantomData,
        })
    }

    fn owned_by(&self, user: &dyn Sid) -> bool {
        self.owner().is_some_and(|owner| same_sid(&owner, user))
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

    /// The DACL's AceCount and AclSize, or `None` for a null DACL.
    fn acl_header(&self) -> Option<(u16, u16)> {
        if self.dacl.is_null() {
            return None;
        }
        // SAFETY: the DACL is non-null and points into the descriptor, which
        // lives as long as `self`, and starts with the 8-byte ACL header.
        Some(unsafe { ((*self.dacl).AceCount, (*self.dacl).AclSize) })
    }

    /// The DACL's entries in order, or `None` for a null DACL (everyone
    /// allowed everything).
    fn entries(&self) -> io::Result<Option<Vec<Ace<'_>>>> {
        let Some((count, _)) = self.acl_header() else {
            return Ok(None);
        };
        (0..u32::from(count))
            .map(|index| self.entry(index))
            .collect::<io::Result<Vec<_>>>()
            .map(Some)
    }

    /// The DACL's entry at `index`, below its AceCount. Each read is checked
    /// against the ACL's AclSize first; an entry that fails a check is
    /// [`Grant::Other`] with no flags.
    fn entry(&self, index: u32) -> io::Result<Ace<'_>> {
        let unreadable = Ace {
            flags: 0,
            grant: Grant::Other,
        };
        let Some((_, acl_size)) = self.acl_header() else {
            return Ok(unreadable);
        };
        let acl_size = usize::from(acl_size);
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: the DACL is non-null and lives as long as `self`; GetAce
        // checks `index` against its AceCount and stores a pointer to that
        // entry, inside the DACL.
        if unsafe { GetAce(self.dacl, index, &mut ace) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let ace = ace.cast::<ACCESS_ALLOWED_ACE>().cast_const();
        // Where the entry starts in the ACL, so each read below can be kept
        // inside AclSize.
        let Some(offset) = ace.addr().checked_sub(self.dacl.addr()) else {
            return Ok(unreadable);
        };
        let within_acl = |len: usize| offset.checked_add(len).is_some_and(|end| end <= acl_size);
        // Nothing promises that an entry after one of a type Windows doesn't
        // check starts DWORD-aligned, as ACE_HEADER and ACCESS_ALLOWED_ACE
        // need.
        if !ace.is_aligned() || !within_acl(size_of::<ACE_HEADER>()) {
            return Ok(unreadable);
        }
        // SAFETY: Windows validated this ACL when it was set. The entry is
        // aligned for ACCESS_ALLOWED_ACE, and its 4-byte header lies inside
        // AclSize (both checked just above).
        let header = unsafe { (*ace).Header };
        let ace_size = usize::from(header.AceSize);
        if !within_acl(ace_size) {
            return Ok(unreadable);
        }
        let flags = header.AceFlags;
        let grant = if header.AceType == ACCESS_DENIED_ACE_TYPE {
            Grant::Deny
        } else if header.AceType == ACCESS_ALLOWED_ACE_TYPE
            && ace_size >= size_of::<ACCESS_ALLOWED_ACE>()
        {
            // SAFETY: an access-allowed entry has ACCESS_ALLOWED_ACE's
            // layout, and this one is aligned for it. Its AceSize, which lies
            // inside AclSize (all checked above), covers all 12 bytes of it:
            // the mask, and the SID's
            // first 4 bytes at `ACE_SID_OFFSET`, which hold the revision and
            // sub-authority count, the only bytes that IsValidSid and
            // GetLengthSid read.
            let (mask, sid, sid_fits) = unsafe {
                let sid: PSID = (&raw const (*ace).SidStart).cast_mut().cast();
                let fits =
                    IsValidSid(sid) != 0 && ACE_SID_OFFSET + GetLengthSid(sid) as usize <= ace_size;
                ((*ace).Mask, sid, fits)
            };
            if sid_fits {
                let sid = HeldSid {
                    sid,
                    _security: PhantomData,
                };
                Grant::Allow { mask, sid }
            } else {
                Grant::Other
            }
        } else {
            Grant::Other
        };
        Ok(Ace { flags, grant })
    }

    /// The flags and mask of the DACL's entry, if the DACL has exactly one
    /// entry and it allows `user`. A null DACL (everyone allowed everything)
    /// has none.
    fn sole_entry_for(&self, user: &dyn Sid) -> io::Result<Option<(u8, u32)>> {
        let Some(entries) = self.entries()? else {
            return Ok(None);
        };
        Ok(match entries.as_slice() {
            [
                Ace {
                    flags,
                    grant: Grant::Allow { mask, sid },
                },
            ] if same_sid(sid, user) => Some((*flags, *mask)),
            _ => None,
        })
    }

    /// Whether every entry of the (non-null) DACL is a deny, or an allow for
    /// the current user, LocalSystem or BUILTIN\Administrators. With
    /// `inherited` false, entries inherited from the parent are skipped.
    fn admits_only_trusted(&self, me: &Me, inherited: bool) -> io::Result<bool> {
        let Some(entries) = self.entries()? else {
            return Ok(false);
        };
        Ok(entries.iter().all(|ace| {
            (!inherited && ace.flags & INHERITED != 0)
                || match &ace.grant {
                    Grant::Allow { sid, .. } => me.may_be_allowed(sid),
                    Grant::Deny => true,
                    Grant::Other => false,
                }
        }))
    }

    /// Owner-only: a protected DACL whose only entry gives `user` full
    /// access, inherited by the files and folders made inside.
    fn dacl_is_owner_only(&self, user: &dyn Sid) -> io::Result<bool> {
        Ok(self.dacl_is_protected()?
            && self.sole_entry_for(user)? == Some((INHERITED_BY_ALL, FILE_ALL_ACCESS)))
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: the descriptor is null (LocalFree ignores it) or the one the
        // call allocated, freed only here, once.
        unsafe { LocalFree(self.descriptor) };
    }
}

/// The error for a reparse point where a private folder must be (see
/// [`REPARSE_KINDS`]).
fn reparse_refused(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "{} is {REPARSE_KINDS} (a reparse point); camilla needs a real folder there",
            path.display()
        ),
    )
}

/// The error for a folder on a file system that can't keep permissions.
fn needs_ntfs(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "{} is on a drive that can't keep file permissions (FAT, exFAT or some network \
             shares); camilla needs a folder on an NTFS drive there",
            path.display()
        ),
    )
}

/// `e` from a security call on `path`, naming the folder. The errors that a
/// file system without ACLs gives become [`needs_ntfs`].
fn security_failed(path: &Path, e: io::Error) -> io::Error {
    let unsupported = [ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION];
    if unsupported
        .iter()
        .any(|&code| e.raw_os_error() == Some(code as i32))
    {
        needs_ntfs(path)
    } else {
        io::Error::new(
            e.kind(),
            format!("can't make {} private to this user: {e}", path.display()),
        )
    }
}

/// The rights [`make_private_dir`] needs: read the owner and DACL, read the
/// attributes, set the DACL. Setting the owner also needs `WRITE_OWNER`.
const READ_AND_SET_DACL: u32 = READ_CONTROL | FILE_READ_ATTRIBUTES | WRITE_DAC;

/// Opens the folder at `path` itself, never a link's target
/// (`FILE_FLAG_OPEN_REPARSE_POINT`), with `access`. The share mode leaves out
/// `FILE_SHARE_DELETE`, so nobody can rename or delete the folder, and put a
/// junction in its place, while the handle is open. A reparse point or a
/// file is refused.
fn open_dir(path: &Path, access: u32) -> io::Result<fs::File> {
    let dir = fs::OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("can't open {} to make it private: {e}", path.display()),
            )
        })?;
    // Read through the handle, so it describes the object the handle holds.
    let attributes = dir.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(reparse_refused(path));
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{} is not a folder", path.display()),
        ));
    }
    Ok(dir)
}

/// Whether the volume that holds `dir` keeps ACLs (`FILE_PERSISTENT_ACLS`).
fn keeps_permissions(dir: &fs::File) -> io::Result<bool> {
    let mut flags: u32 = 0;
    // SAFETY: the borrow of `dir` keeps the handle open for the call. The
    // name buffers are null with size 0 and the other outputs are null (not
    // asked for); the call writes the flags to `flags`.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            dir.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut flags,
            ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(flags & FILE_PERSISTENT_ACLS != 0)
}

/// Makes `path` private: the current user owns it, and its protected DACL
/// has one entry, full access for the current user, inherited by files (OI)
/// and folders (CI) made inside (04 M1, M2, T5.5). Specific rights (`FA`),
/// not generic ones, so Windows stores the entry as it is.
///
/// Everything after creation goes through one handle to the folder itself
/// ([`open_dir`]), so a junction swapped in can't redirect it. A folder that
/// another user owns is refused ([`owner_is_trusted`]). A folder that is
/// already private is left alone: setting the DACL again would walk the
/// whole tree to re-propagate it. The first time, the whole tree is checked
/// ([`check_tree`], deep), so propagation never runs over a link or another
/// account's entry. Then SetSecurityInfo propagates the entry to the files
/// and folders already inside, and the whole tree is checked again, reading
/// every DACL entry.
pub(crate) fn make_private_dir(path: &Path) -> io::Result<()> {
    // Checked before creating, so no folder is made through a link.
    if fs::symlink_metadata(path)
        .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    {
        return Err(reparse_refused(path));
    }
    fs::create_dir_all(path)?;
    // WRITE_OWNER only if granted: under `C:\`, a folder a user creates is
    // theirs but its inherited DACL grants Modify, not WRITE_OWNER, and the
    // owner needs only WRITE_DAC (which owners always have) to set the DACL.
    // Each open checks its own handle.
    let (dir, can_set_owner) = match open_dir(path, READ_AND_SET_DACL | WRITE_OWNER) {
        Ok(dir) => (dir, true),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            (open_dir(path, READ_AND_SET_DACL)?, false)
        }
        Err(e) => return Err(e),
    };
    let keeps = keeps_permissions(&dir).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "can't tell whether {} keeps file permissions: {e}",
                path.display()
            ),
        )
    })?;
    if !keeps {
        return Err(needs_ntfs(path));
    }
    let me = Me::current()?;
    let security = Security::of_handle(dir.as_handle(), SE_FILE_OBJECT)
        .map_err(|e| security_failed(path, e))?;
    let owner_trusted = security
        .owner()
        .is_some_and(|owner| me.trusts_owner(&owner));
    if !owner_trusted {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "the folder {} belongs to another OS user; camilla needs a folder of its own there",
                path.display()
            ),
        ));
    }
    let owned = security.owned_by(&me.user);
    if owned && security.dacl_is_owner_only(&me.user)? {
        return Ok(());
    }
    // Owned by Administrators (an elevated run): make the user the owner, so
    // a later run that isn't elevated accepts the folder.
    let new_owner: Option<&dyn Sid> = if owned {
        None
    } else if can_set_owner {
        Some(&me.user)
    } else {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "can't make this user the owner of {}; camilla needs a folder of its own there",
                path.display()
            ),
        ));
    };
    // Before propagation runs over the tree: nothing inside may be a link
    // for it to follow, belong to another account, or carry an entry of its
    // own that lets another account in (T5.5).
    let strict = |scope| Rules {
        scope,
        owners: Owners::Strict,
    };
    check_tree(path, true, strict(Scope::ExplicitUnlessProtected), &me)?;
    let descriptor = Descriptor::from_sddl(&format!("D:P(A;OICI;FA;;;{})", sid_text(&me.user)?))?;
    set_protected_dacl(dir.as_handle(), &descriptor, new_owner)
        .map_err(|e| security_failed(path, e))?;
    // After propagation, every entry: one that only claimed to be inherited
    // (set raw, without auto-inheritance) may have been kept as explicit, and
    // propagation may have stopped partway. The folder itself is private by
    // now; an error here still names the entry.
    check_tree(path, true, strict(Scope::Every), &me)
}

/// Sets the protected DACL of `descriptor` on the file or folder behind
/// `handle`, and makes `owner` its owner if given. SetSecurityInfo
/// propagates the DACL's inheritable entries to the entries already inside a
/// folder. The handle needs WRITE_DAC, and WRITE_OWNER for an owner.
fn set_protected_dacl(
    handle: BorrowedHandle<'_>,
    descriptor: &Descriptor,
    owner: Option<&dyn Sid>,
) -> io::Result<()> {
    let dacl = descriptor.dacl()?;
    let (what, owner) = match owner {
        Some(owner) => (
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            owner.psid(),
        ),
        None => (DACL_SECURITY_INFORMATION, ptr::null_mut()),
    };
    // SAFETY: the borrow keeps `handle` open for the call. The owner SID is
    // null (the owner stays) or valid while borrowed (`Sid`), and the DACL
    // points into `descriptor`, which outlives the call. The group and SACL
    // are null: left as they are.
    let status = unsafe {
        SetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            what | PROTECTED_DACL_SECURITY_INFORMATION,
            owner,
            ptr::null_mut(),
            dacl,
            ptr::null(),
        )
    };
    win32(status)
}

/// Checks the entries inside the private folder `dir` (see the docs in
/// `platform`): the direct ones, or with `deep` the whole tree. The folder
/// is private, so every DACL entry is read ([`Scope::Every`]), and an entry
/// may belong to Administrators ([`Owners::AdministratorsToo`]).
pub(crate) fn check_private_tree(dir: &Path, deep: bool) -> io::Result<()> {
    let rules = Rules {
        scope: Scope::Every,
        owners: Owners::AdministratorsToo,
    };
    check_tree(dir, deep, rules, &Me::current()?)
}

/// Which owners [`check_entry`] accepts (phase 14 decision 6).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owners {
    /// [`owner_is_trusted`]: before and while a folder is first made
    /// private.
    Strict,
    /// [`entry_owner_is_trusted`]: inside a folder that is already private.
    AdministratorsToo,
}

impl Owners {
    /// Whether `owner` may own an entry, for the current user `me`.
    fn accept(self, owner: &dyn Sid, me: &Me) -> bool {
        self.accepts(owner, &me.user, &me.default_owner, &me.administrators)
    }

    /// [`Self::accept`] with the SIDs given, for tests.
    fn accepts(
        self,
        owner: &dyn Sid,
        user: &dyn Sid,
        default_owner: &dyn Sid,
        administrators: &dyn Sid,
    ) -> bool {
        match self {
            Self::Strict => owner_is_trusted(owner, user, default_owner, administrators),
            Self::AdministratorsToo => entry_owner_is_trusted(owner, user, administrators),
        }
    }
}

/// How [`check_tree`] checks entries.
#[derive(Clone, Copy)]
struct Rules {
    scope: Scope,
    owners: Owners,
}

/// Which DACL entries [`check_entry`] reads (T5.5).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Every entry. The folder is private, so even an inherited entry must
    /// have come from it; or the entry lies under a protected folder, which
    /// propagation doesn't enter, so its inherited entries stay.
    Every,
    /// Before the folder first becomes private: an unprotected DACL's
    /// explicit entries only, since propagation is about to replace its
    /// inherited ones (a folder under `%LOCALAPPDATA%` inherits SYSTEM and
    /// Administrators, one under `C:\` Authenticated Users). Every entry of
    /// a protected DACL, and everything under it.
    ExplicitUnlessProtected,
}

fn check_tree(dir: &Path, deep: bool, rules: Rules, me: &Me) -> io::Result<()> {
    // A stack, not recursion: a deep tree can't overflow it. Each folder
    // carries the scope for its entries.
    let mut folders = vec![(dir.to_path_buf(), rules.scope)];
    while let Some((folder, scope)) = folders.pop() {
        let listing_failed = |e: io::Error| {
            io::Error::new(e.kind(), format!("can't list {}: {e}", folder.display()))
        };
        for entry in fs::read_dir(&folder).map_err(listing_failed)? {
            let path = entry.map_err(listing_failed)?.path();
            if let Some(inner) = check_entry(&path, scope, rules.owners, me)?
                && deep
            {
                folders.push((path, inner));
            }
        }
    }
    Ok(())
}

/// Checks one entry inside a private folder through a handle to the entry
/// itself (`FILE_FLAG_OPEN_REPARSE_POINT`), opened only to read. Refuses a
/// reparse point, an owner that `owners` doesn't accept, a null DACL, and
/// an allow entry (or an entry of a type it doesn't read) for anyone but the
/// current user, LocalSystem and BUILTIN\Administrators, among the entries
/// `scope` covers: inherited ones are read too for [`Scope::Every`] or a
/// protected DACL. For a folder, returns the scope for its entries: every
/// entry under a protected folder.
fn check_entry(path: &Path, scope: Scope, owners: Owners, me: &Me) -> io::Result<Option<Scope>> {
    let entry = fs::OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                foreign_entry(path, "doesn't let this user read its permissions")
            } else {
                io::Error::new(e.kind(), format!("can't open {}: {e}", path.display()))
            }
        })?;
    let attributes = entry
        .metadata()
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("can't read the attributes of {}: {e}", path.display()),
            )
        })?
        .file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(foreign_entry(path, &format!("is {REPARSE_KINDS}")));
    }
    let unreadable = |e: io::Error| {
        io::Error::new(
            e.kind(),
            format!("can't read the permissions of {}: {e}", path.display()),
        )
    };
    let security = Security::of_handle(entry.as_handle(), SE_FILE_OBJECT).map_err(unreadable)?;
    let owner_trusted = security
        .owner()
        .is_some_and(|owner| owners.accept(&owner, me));
    if !owner_trusted {
        return Err(foreign_entry(path, "belongs to another account"));
    }
    if security.dacl.is_null() {
        return Err(foreign_entry(
            path,
            "has a null DACL, which lets every account in",
        ));
    }
    let protected = security.dacl_is_protected().map_err(unreadable)?;
    let inherited_too = protected || scope == Scope::Every;
    if !security
        .admits_only_trusted(me, inherited_too)
        .map_err(unreadable)?
    {
        return Err(foreign_entry(
            path,
            "has a permission entry that lets another account in",
        ));
    }
    let is_folder = attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    Ok(is_folder.then_some(if protected { Scope::Every } else { scope }))
}

/// The error for an entry of a private folder that another account made or
/// changed.
fn foreign_entry(path: &Path, what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{} {what}: another account made or changed it, so camilla won't keep data in \
             this folder until that entry is removed",
            path.display()
        ),
    )
}

/// Whether `path` is a folder that the current user owns, with a protected
/// DACL whose only entry gives the current user full access, inherited by
/// the files and folders made inside.
pub(crate) fn dir_is_private(path: &Path) -> io::Result<bool> {
    if !fs::metadata(path)?.is_dir() {
        return Ok(false);
    }
    let me = Me::current()?;
    let security = Security::of_path(path)?;
    Ok(security.owned_by(&me.user) && security.dacl_is_owner_only(&me.user)?)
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

/// Creates the first instance of `\\.\pipe\camilla-<hash>`, owned by the
/// current user (even in an elevated run, whose default owner is
/// Administrators), with a protected DACL whose one entry allows the current
/// user (Windows' default pipe DACL lets Everyone read). Call it only while
/// holding the instance lock.
pub(crate) fn bind(run: &Path) -> io::Result<Listener> {
    let name = pipe_name(run)?;
    let me = sid_text(&Me::current()?.user)?;
    let access = Descriptor::from_sddl(&format!("O:{me}D:P(A;;GA;;;{me})"))?;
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
fn server_user(pipe: &NamedPipeClient) -> io::Result<TokenSid> {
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
    TokenSid::of(&process_token(process.0)?, TokenField::User)
}

/// Refuses a pipe whose server process runs as another OS user, or whose
/// pipe object another user owns ([`pipe_is_ours`]): a squatter on the
/// predictable name could otherwise answer `Boot` with a path of its choosing
/// (04 M1, T13.1).
fn check_server(pipe: &NamedPipeClient, me: &Me) -> io::Result<()> {
    let unknown = |e: io::Error| {
        io::Error::new(
            e.kind(),
            format!("can't tell which OS user runs the instance's pipe: {e}"),
        )
    };
    let server = server_user(pipe).map_err(unknown)?;
    let security = Security::of_handle(pipe.as_handle(), SE_KERNEL_OBJECT).map_err(unknown)?;
    let owner = security.owner();
    if pipe_is_ours(&server, owner.as_ref().map(|owner| owner as &dyn Sid), me) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the instance's pipe is served or owned by another OS user",
        ))
    }
}

/// Opens the pipe, trying again while every instance is busy (the caller
/// bounds the wait), and refuses a pipe that another OS user serves or owns
/// ([`check_server`]). Tokio's client asks for `SECURITY_IDENTIFICATION`, so
/// the server can't impersonate the client.
pub(crate) async fn connect(run: &Path) -> io::Result<NamedPipeClient> {
    let name = pipe_name(run)?;
    loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => {
                check_server(&client, &Me::current()?)?;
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
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::Security::SetKernelObjectSecurity;

    /// Whether the DACL has exactly one entry, and it allows `user`.
    fn only_entry_allows(security: &Security, user: &dyn Sid) -> bool {
        security.sole_entry_for(user).unwrap().is_some()
    }

    /// The DACL's bytes, to tell whether it changed.
    fn dacl_bytes(security: &Security) -> Vec<u8> {
        assert!(!security.dacl.is_null(), "a null DACL");
        // SAFETY: the DACL points into the descriptor, which lives as long as
        // `security`, and AclSize is the DACL's size, which Windows wrote.
        unsafe {
            let len = usize::from((*security.dacl).AclSize);
            std::slice::from_raw_parts(security.dacl.cast::<u8>(), len).to_vec()
        }
    }

    /// Makes a junction at `link` to `target`. Unlike a symbolic link, a
    /// junction needs no privilege.
    fn junction(link: &Path, target: &Path) {
        let status = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed: {status}");
    }

    /// Fails if the pipe is created without its security attributes: the
    /// default DACL has several entries (SYSTEM, Administrators, Everyone).
    #[tokio::test]
    async fn m1_pipe_dacl_allows_only_the_current_user() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        prepare(&run).unwrap();
        let _listener = bind(&run).unwrap();
        // `connect` also checks the server's user and the pipe's owner.
        let client = connect(&run).await.unwrap();
        let me = Me::current().unwrap();
        let security = Security::of_handle(client.as_handle(), SE_KERNEL_OBJECT).unwrap();
        assert!(security.owned_by(&me.user));
        assert!(security.dacl_is_protected().unwrap());
        assert!(only_entry_allows(&security, &me.user));
    }

    /// The decision `check_server` makes, with LocalSystem in each SID slot
    /// (04 M1, T13.1).
    #[test]
    fn m1_pipe_of_another_user_is_refused() {
        let me = Me::current().unwrap();
        let system = LocalSid::parse(LOCAL_SYSTEM).unwrap();
        assert!(pipe_is_ours(&me.user, Some(&me.user), &me));
        assert!(
            !pipe_is_ours(&system, Some(&me.user), &me),
            "served by LocalSystem"
        );
        assert!(
            !pipe_is_ours(&me.user, Some(&system), &me),
            "owned by LocalSystem"
        );
        assert!(!pipe_is_ours(&system, Some(&system), &me), "both");
        assert!(!pipe_is_ours(&me.user, None, &me), "no owner");
    }

    /// Administrators may own the folder or pipe only when the token makes
    /// them the default owner, as an elevated run does (04 M1, T5.5).
    #[test]
    fn m1_administrators_owner_only_for_an_elevated_run() {
        let me = Me::current().unwrap();
        let admins = LocalSid::parse(ADMINISTRATORS).unwrap();
        let system = LocalSid::parse(LOCAL_SYSTEM).unwrap();
        // A normal run: the user is the default owner.
        assert!(owner_is_trusted(&me.user, &me.user, &me.user, &admins));
        assert!(!owner_is_trusted(&admins, &me.user, &me.user, &admins));
        // An elevated run: Administrators is the default owner.
        assert!(owner_is_trusted(&admins, &me.user, &admins, &admins));
        assert!(!owner_is_trusted(&system, &me.user, &admins, &admins));
    }

    /// Phase 14 decision 6 (b): an entry inside a private folder may be
    /// owned by Administrators in an ordinary run too; LocalSystem and other
    /// accounts may not, and the folder itself keeps the stricter rule.
    #[test]
    fn d6_administrators_may_own_entries_in_any_run() {
        let me = Me::current().unwrap();
        let admins = LocalSid::parse(ADMINISTRATORS).unwrap();
        let system = LocalSid::parse(LOCAL_SYSTEM).unwrap();
        assert!(entry_owner_is_trusted(&me.user, &me.user, &admins));
        assert!(entry_owner_is_trusted(&admins, &me.user, &admins));
        assert!(!entry_owner_is_trusted(&system, &me.user, &admins));
        // In an ordinary run (default owner = the user), the folder's rule
        // still refuses Administrators.
        assert!(!owner_is_trusted(&admins, &me.user, &me.user, &admins));
    }

    /// Phase 14 decision 6 re-review: which rule each walk uses. `Strict`
    /// (make_private_dir's walks) refuses Administrators in an ordinary
    /// run; `AdministratorsToo` (check_private_tree) accepts them; both
    /// refuse LocalSystem. A fixed user SID, so an elevated CI runner gives
    /// the same answers. Which walk passes which rule is checked by
    /// reading the code: the runner can't tell the two apart.
    #[test]
    fn d6_owners_rules() {
        let user = LocalSid::parse("S-1-5-21-1-2-3-1001").unwrap();
        let admins = LocalSid::parse(ADMINISTRATORS).unwrap();
        let system = LocalSid::parse(LOCAL_SYSTEM).unwrap();
        for owners in [Owners::Strict, Owners::AdministratorsToo] {
            assert!(owners.accepts(&user, &user, &user, &admins));
            assert!(!owners.accepts(&system, &user, &user, &admins));
        }
        assert!(!Owners::Strict.accepts(&admins, &user, &user, &admins));
        assert!(Owners::AdministratorsToo.accepts(&admins, &user, &user, &admins));
        // In an elevated run both accept Administrators.
        assert!(Owners::Strict.accepts(&admins, &user, &admins, &admins));
    }

    /// `privilege` reads the token without failing; CI's answer depends on
    /// how the runner is set up, so only the call is checked.
    #[test]
    fn d6_privilege_reads_the_token() {
        privilege().unwrap();
    }

    #[test]
    fn m1_run_folder_dacl_allows_only_the_current_user() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        fs::create_dir(&run).unwrap();
        // A file made before the folder is private: propagation reaches it.
        let old = run.join("old.txt");
        fs::write(&old, b"x").unwrap();
        assert!(
            !dir_is_private(&run).unwrap(),
            "a new folder inherits its parent's entries"
        );
        prepare(&run).unwrap();
        let me = Me::current().unwrap();
        let security = Security::of_path(&run).unwrap();
        assert!(security.owned_by(&me.user));
        assert!(security.dacl_is_protected().unwrap());
        assert!(only_entry_allows(&security, &me.user));
        assert!(dir_is_private(&run).unwrap());
        assert!(only_entry_allows(
            &Security::of_path(&old).unwrap(),
            &me.user
        ));

        // A file made inside (a boot file, say) inherits the one entry.
        let file = run.join("boot-0123456789abcdef.html");
        fs::write(&file, b"x").unwrap();
        assert!(only_entry_allows(
            &Security::of_path(&file).unwrap(),
            &me.user
        ));

        // Again: already private, so nothing changes.
        prepare(&run).unwrap();
        assert!(dir_is_private(&run).unwrap());
    }

    /// A junction where the folder must be is refused, both by the check
    /// before creating and by the handle check after it, and its target is
    /// left alone (04 M1, T5.5).
    #[test]
    fn m1_private_dir_refuses_a_junction() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = dir.path().join("link");
        junction(&link, &target);
        let before = dacl_bytes(&Security::of_path(&target).unwrap());

        let err = make_private_dir(&link).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
        // As if the junction had been swapped in after the first check.
        let err = open_dir(&link, READ_AND_SET_DACL).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
        assert_eq!(
            dacl_bytes(&Security::of_path(&target).unwrap()),
            before,
            "the junction's target is untouched"
        );
    }

    /// A folder `outside` with a file in it, and their DACLs' bytes.
    fn outside_tree(root: &Path) -> (PathBuf, Vec<u8>, Vec<u8>) {
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap();
        let note = outside.join("note.txt");
        fs::write(&note, b"x").unwrap();
        let folder = dacl_bytes(&Security::of_path(&outside).unwrap());
        let file = dacl_bytes(&Security::of_path(&note).unwrap());
        (outside, folder, file)
    }

    /// Asserts that `outside_tree`'s DACLs are as they were.
    fn assert_untouched(outside: &Path, folder: &[u8], file: &[u8]) {
        let now = dacl_bytes(&Security::of_path(outside).unwrap());
        assert_eq!(now, folder, "the junction's target is untouched");
        let now = dacl_bytes(&Security::of_path(&outside.join("note.txt")).unwrap());
        assert_eq!(now, file, "the file in the junction's target is untouched");
    }

    /// Gives `path` a protected DACL from `sddl`, as another account could.
    fn set_dacl(path: &Path, sddl: &str) {
        let folder = open_dir(path, READ_AND_SET_DACL).unwrap();
        let descriptor = Descriptor::from_sddl(sddl).unwrap();
        set_protected_dacl(folder.as_handle(), &descriptor, None).unwrap();
    }

    /// Sets the folder `path`'s DACL from `sddl` exactly as given, without
    /// the automatic inheritance SetSecurityInfo applies: entries flagged
    /// inherited (`ID`) stay as written, and `D:NO_ACCESS_CONTROL` leaves a
    /// null DACL. A low-level call by another account could do the same.
    fn set_dacl_raw(path: &Path, sddl: &str) {
        let folder = open_dir(path, READ_AND_SET_DACL).unwrap();
        let descriptor = Descriptor::from_sddl(sddl).unwrap();
        // SAFETY: the borrow of `folder` keeps the handle open, with
        // WRITE_DAC, for the call; the descriptor is valid while
        // `descriptor` lives, which covers the call.
        let ok = unsafe {
            SetKernelObjectSecurity(
                folder.as_raw_handle(),
                DACL_SECURITY_INFORMATION,
                descriptor.0,
            )
        };
        assert_ne!(ok, 0, "{}", io::Error::last_os_error());
    }

    /// The current user's SID as SDDL text.
    fn my_sid() -> String {
        sid_text(&Me::current().unwrap().user).unwrap()
    }

    /// An ordinary tree passes, with a folder camilla made private inside
    /// (as `run` and `logs` are): the deep check when the folder first
    /// becomes private, then the shallow and deep checks (T5.5).
    #[test]
    fn t5_5_private_tree_passes_an_ordinary_tree() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(data.join("sources").join("notes")).unwrap();
        fs::write(data.join("sources").join("notes").join("a.md"), b"x").unwrap();
        fs::write(data.join(".camilla-data"), b"").unwrap();
        make_private_dir(&data.join("run")).unwrap();

        make_private_dir(&data).unwrap();
        assert!(dir_is_private(&data).unwrap());
        check_private_tree(&data, false).unwrap();
        check_private_tree(&data, true).unwrap();
    }

    /// A child folder whose protected DACL lets Everyone in, set after the
    /// folder became private, is found on the next start's shallow check
    /// and named (T5.5, 04 M1, M2).
    #[test]
    fn t5_5_private_tree_refuses_a_child_with_its_own_dacl() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let sources = data.join("sources");
        fs::create_dir_all(&sources).unwrap();
        make_private_dir(&data).unwrap();
        check_private_tree(&data, false).unwrap();

        set_dacl(&sources, "D:P(A;OICI;FA;;;WD)");
        let err = check_private_tree(&data, false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("sources"), "{err}");
        assert!(err.to_string().contains("another account"), "{err}");
    }

    /// An explicit entry for Everyone on an unprotected folder survives
    /// propagation, so it is refused: by the shallow check once the folder
    /// is private, and by the deep check before it first becomes private
    /// (T5.5, 04 M1, M2).
    #[test]
    fn t5_5_private_tree_refuses_an_explicit_entry_for_another_sid() {
        let dir = tempfile::tempdir().unwrap();
        let explicit_everyone = format!("D:(A;OICI;FA;;;WD)(A;OICIID;FA;;;{})", my_sid());

        let data = dir.path().join("data");
        let sources = data.join("sources");
        fs::create_dir_all(&sources).unwrap();
        make_private_dir(&data).unwrap();
        set_dacl_raw(&sources, &explicit_everyone);
        let err = check_private_tree(&data, false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("sources"), "{err}");

        let fresh = dir.path().join("fresh");
        let sources = fresh.join("sources");
        fs::create_dir_all(&sources).unwrap();
        set_dacl_raw(&sources, &explicit_everyone);
        let err = make_private_dir(&fresh).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("sources"), "{err}");
        assert!(!dir_is_private(&fresh).unwrap());
    }

    /// A null DACL, protected or not, lets every account in (T5.5, 04 M1).
    #[test]
    fn t5_5_private_tree_refuses_a_null_dacl() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let sources = data.join("sources");
        fs::create_dir_all(&sources).unwrap();
        make_private_dir(&data).unwrap();
        set_dacl_raw(&sources, "D:NO_ACCESS_CONTROL");
        let err = check_private_tree(&data, false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("null DACL"), "{err}");
    }

    /// An object entry is a type the check doesn't read, so it counts as
    /// letting another account in, even with no object type set (T5.5,
    /// 04 M1).
    #[test]
    fn t5_5_private_tree_refuses_an_object_entry() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let sources = data.join("sources");
        fs::create_dir_all(&sources).unwrap();
        make_private_dir(&data).unwrap();
        set_dacl_raw(
            &sources,
            &format!("D:(OA;;FA;;;WD)(A;OICI;FA;;;{})", my_sid()),
        );
        let err = check_private_tree(&data, false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("sources"), "{err}");
        assert!(err.to_string().contains("permission entry"), "{err}");
    }

    /// A deny entry lets no one in, so one for Everyone passes. Its mask
    /// (FILE_WRITE_EA) is one the tests never need, since the user is in
    /// Everyone too (T5.5).
    #[test]
    fn t5_5_private_tree_accepts_a_deny_entry_for_everyone() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let sources = data.join("sources");
        fs::create_dir_all(&sources).unwrap();
        make_private_dir(&data).unwrap();
        set_dacl_raw(
            &sources,
            &format!("D:(D;;0x10;;;WD)(A;OICI;FA;;;{})", my_sid()),
        );
        check_private_tree(&data, false).unwrap();
        check_private_tree(&data, true).unwrap();
    }

    /// A protected child that lets in only LocalSystem, Administrators and
    /// the user passes (T5.5).
    #[test]
    fn t5_5_private_tree_accepts_system_and_administrators() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let sources = data.join("sources");
        fs::create_dir_all(&sources).unwrap();
        make_private_dir(&data).unwrap();
        set_dacl(
            &sources,
            &format!(
                "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})",
                my_sid()
            ),
        );
        check_private_tree(&data, false).unwrap();
        check_private_tree(&data, true).unwrap();
    }

    /// A tree made before the folder was private, whose entries inherit
    /// SYSTEM, Administrators and Authenticated Users (as under
    /// `%LOCALAPPDATA%` or `C:\`), passes the deep check, since propagation
    /// replaces those entries; then the folder is private and both checks
    /// pass (T5.5).
    #[test]
    fn t5_5_private_dir_accepts_a_tree_that_inherits_broad_entries() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir(&data).unwrap();
        set_dacl(
            &data,
            &format!(
                "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1301bf;;;AU)(A;OICI;FA;;;{})",
                my_sid()
            ),
        );
        let notes = data.join("sources").join("notes");
        fs::create_dir_all(&notes).unwrap();
        fs::write(notes.join("a.md"), b"x").unwrap();
        // Every inherited entry is read once the folder is private.
        assert!(check_private_tree(&data, false).is_err());

        make_private_dir(&data).unwrap();
        assert!(dir_is_private(&data).unwrap());
        check_private_tree(&data, false).unwrap();
        check_private_tree(&data, true).unwrap();
    }

    /// Propagation doesn't enter a protected folder, so what lies under one
    /// keeps its inherited entries: before the folder first becomes private
    /// they are read too, and one for Everyone is refused (T5.5, 04 M1, M2).
    #[test]
    fn t5_5_private_dir_refuses_inherited_everyone_under_a_protected_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let boxed = data.join("box");
        let inner = boxed.join("inner");
        fs::create_dir_all(&inner).unwrap();
        let me = my_sid();
        set_dacl(&boxed, &format!("D:P(A;OICI;FA;;;{me})"));
        set_dacl_raw(&inner, &format!("D:(A;OICIID;FA;;;WD)(A;OICIID;FA;;;{me})"));

        let err = make_private_dir(&data).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("inner"), "{err}");
        assert!(!dir_is_private(&data).unwrap());
    }

    /// An entry for Everyone flagged inherited but set raw, two levels down
    /// in a folder that isn't private yet, passes the walk before
    /// propagation, which skips inherited entries on an unprotected DACL.
    /// Either propagation replaces it, and the deep check passes after; or
    /// it is kept, and the walk after propagation names the folder. Never
    /// `Ok` with the entry still there (T5.5, 04 M1, M2).
    #[test]
    fn t5_5_private_dir_strips_a_forged_inherited_entry() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let notes = data.join("sources").join("notes");
        fs::create_dir_all(&notes).unwrap();
        set_dacl_raw(
            &notes,
            &format!("D:(A;OICIID;FA;;;WD)(A;OICIID;FA;;;{})", my_sid()),
        );

        let made = make_private_dir(&data);
        // Either way the walk before propagation passed, so the folder
        // itself is private.
        assert!(dir_is_private(&data).unwrap());
        match made {
            Ok(()) => check_private_tree(&data, true).unwrap(),
            Err(err) => {
                assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
                assert!(err.to_string().contains("notes"), "{err}");
            }
        }
    }

    /// A junction planted two levels down in a folder that isn't private yet
    /// stops `make_private_dir` before propagation runs: the folder stays
    /// as it was, and so does the junction's target. A shallow check doesn't
    /// look that far; a deep one does (T5.5, 04 M1).
    #[test]
    fn t5_5_private_dir_refuses_a_tree_with_a_junction() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let deep = data.join("sources").join("deep");
        fs::create_dir_all(&deep).unwrap();
        let (outside, folder, file) = outside_tree(dir.path());
        junction(&deep.join("link"), &outside);

        let err = make_private_dir(&data).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("junction"), "{err}");
        assert!(!dir_is_private(&data).unwrap());
        assert_untouched(&outside, &folder, &file);

        check_private_tree(&data, false).unwrap();
        check_private_tree(&data, true).unwrap_err();
    }

    /// What the race window in `make_private_dir` would cost: a junction
    /// planted after the tree check, before propagation. Microsoft's docs
    /// don't say whether propagation follows it; this does, by setting the
    /// DACL without the check and looking at the target (04 M1, T5.5).
    #[test]
    fn m1_propagation_alone_stays_out_of_a_junction() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir(&data).unwrap();
        let (outside, folder, file) = outside_tree(dir.path());
        junction(&data.join("link"), &outside);

        let me = Me::current().unwrap();
        let sddl = format!("D:P(A;OICI;FA;;;{})", sid_text(&me.user).unwrap());
        set_dacl(&data, &sddl);
        assert_untouched(&outside, &folder, &file);
    }
}
