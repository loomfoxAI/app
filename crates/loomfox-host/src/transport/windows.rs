//! Windows: an AF_UNIX socket (`uds_windows`) in a folder whose access list names only this
//! user, and the peer's user SID (from `SIO_AF_UNIX_GETPEERPID`) compared with ours.

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawSocket;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree};
use windows_sys::Win32::Networking::WinSock::{SIO_AF_UNIX_GETPEERPID, SOCKET, WSAIoctl};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
    SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetLengthSid, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, GetCurrentProcess, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

pub use uds_windows::{UnixListener as Listener, UnixStream as Stream};

fn not_ours(dir: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not our folder", dir.display()))
}

/// Makes `dir` if needed and gives it an access list naming only this user (not inherited
/// from above), the equivalent of 0700. A link, a file, or a folder we may not change is refused.
pub fn prepare_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(not_ours(dir));
    }
    restrict_to_user(dir).map_err(|_| not_ours(dir))
}

pub fn try_lock(lock: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(lock)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// The folder admits only this user, and a new socket inherits that; a socket left by a host
/// that crashed is removed first. `publish` runs before binding, so host.pid is there by then.
pub fn listen(socket: &Path, publish: impl FnOnce() -> io::Result<()>) -> io::Result<Listener> {
    publish()?;
    let _ = fs::remove_file(socket);
    Listener::bind(socket)
}

pub fn same_user(stream: &Stream) -> bool {
    peer_pid(stream).and_then(process_user).is_some_and(|sid| is_ours(&sid))
}

pub fn detach(command: &mut Command) -> &mut Command {
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
}

/// Whether `sid` (a SID's bytes) is this process's user.
fn is_ours(sid: &[u8]) -> bool {
    current_user().is_some_and(|ours| ours == sid)
}

fn peer_pid(stream: &Stream) -> Option<u32> {
    let mut pid: u32 = 0;
    let mut returned: u32 = 0;
    // SAFETY: SIO_AF_UNIX_GETPEERPID writes one u32 into `pid` for a connected socket we own.
    let failed = unsafe {
        WSAIoctl(
            stream.as_raw_socket() as SOCKET,
            SIO_AF_UNIX_GETPEERPID,
            ptr::null(),
            0,
            (&mut pid as *mut u32).cast::<c_void>(),
            size_of::<u32>() as u32,
            &mut returned,
            ptr::null_mut(),
            None,
        )
    } != 0;
    (!failed && pid != 0).then_some(pid)
}

fn current_user() -> Option<Vec<u8>> {
    // SAFETY: the pseudo handle for this process needs no closing.
    token_user(unsafe { GetCurrentProcess() })
}

fn process_user(pid: u32) -> Option<Vec<u8>> {
    // SAFETY: a handle opened only to read the process's token; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let user = token_user(process);
    // SAFETY: `process` was opened above.
    unsafe { CloseHandle(process) };
    user
}

/// The user SID of `process`'s token, as bytes.
fn token_user(process: HANDLE) -> Option<Vec<u8>> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: writes a token handle we close below.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let mut needed = 0;
    // SAFETY: the first call only reports the size needed.
    unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed) };
    // u64s, so the TOKEN_USER written into it is aligned.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds `needed` bytes.
    let ok = unsafe { GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), needed, &mut needed) } != 0;
    // SAFETY: `token` was opened above.
    unsafe { CloseHandle(token) };
    if !ok {
        return None;
    }
    // SAFETY: GetTokenInformation wrote a TOKEN_USER whose SID points into `buffer`.
    unsafe {
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let sid = user.User.Sid;
        let len = GetLengthSid(sid) as usize;
        Some(std::slice::from_raw_parts(sid.cast::<u8>(), len).to_vec())
    }
}

/// This user's SID as text (`S-1-5-21-…`), for an SDDL string.
fn current_user_string() -> Option<String> {
    let mut sid = current_user()?;
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: `sid` holds a valid SID; the string is freed with LocalFree below.
    if unsafe { ConvertSidToStringSidW(sid.as_mut_ptr().cast(), &mut text) } == 0 {
        return None;
    }
    // SAFETY: `text` is a NUL-terminated wide string from the call above.
    let out = unsafe { wide_to_string(text) };
    unsafe { LocalFree(text.cast()) };
    Some(out)
}

/// Reads a NUL-terminated wide string.
unsafe fn wide_to_string(text: *const u16) -> String {
    let mut len = 0;
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe {
        while *text.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// The access list this user's folders get: full control for this user, inherited by what is
/// made inside, and nothing inherited from the parent.
fn user_only_sddl() -> io::Result<String> {
    let sid = current_user_string().ok_or_else(io::Error::last_os_error)?;
    Ok(format!("D:P(A;OICI;FA;;;{sid})"))
}

fn restrict_to_user(dir: &Path) -> io::Result<()> {
    let sddl: Vec<u16> = user_only_sddl()?.encode_utf16().chain(Some(0)).collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    // SAFETY: `sddl` is NUL-terminated; the descriptor is freed with LocalFree below.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, ptr::null_mut())
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let (mut present, mut defaulted) = (0, 0);
    let mut dacl: *mut ACL = ptr::null_mut();
    // SAFETY: reads the DACL pointer out of the descriptor made above.
    let found = unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) } != 0;
    let result = if found && present != 0 {
        let name = wide(dir);
        // SAFETY: `name` is NUL-terminated and `dacl` lives in `descriptor` until it is freed.
        let error = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                dacl,
                ptr::null(),
            )
        };
        if error == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(error as i32)) }
    } else {
        Err(io::Error::last_os_error())
    };
    // SAFETY: made by ConvertStringSecurityDescriptorToSecurityDescriptorW above.
    unsafe { LocalFree(descriptor) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSidToSidW, GetNamedSecurityInfoW,
    };

    /// What `path`'s access list says: whether it is protected from inheritance, and each
    /// entry's type, flags, access mask and SID bytes. Also the list as SDDL, for messages.
    struct Dacl {
        protected: bool,
        entries: Vec<(u8, u8, u32, Vec<u8>)>,
        sddl: String,
    }

    fn dacl_of(path: &Path) -> Dacl {
        use windows_sys::Win32::Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, AclSizeInformation, GetAce, GetAclInformation, GetSecurityDescriptorControl,
            SE_DACL_PROTECTED, ACL_SIZE_INFORMATION,
        };
        let name = wide(path);
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let mut dacl: *mut ACL = ptr::null_mut();
        let error = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut dacl,
                ptr::null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(error, ERROR_SUCCESS);
        let (mut control, mut revision) = (0u16, 0u32);
        assert_ne!(unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) }, 0);
        let mut size: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            GetAclInformation(dacl, (&mut size as *mut ACL_SIZE_INFORMATION).cast(), size_of::<ACL_SIZE_INFORMATION>() as u32, AclSizeInformation)
        };
        assert_ne!(ok, 0);
        let mut entries = Vec::new();
        for index in 0..size.AceCount {
            let mut ace: *mut c_void = ptr::null_mut();
            assert_ne!(unsafe { GetAce(dacl, index, &mut ace) }, 0);
            let header = unsafe { &*ace.cast::<ACE_HEADER>() };
            // Every entry here is ACCESS_ALLOWED (type 0) or would fail the type check below.
            let allowed = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
            let sid = (&allowed.SidStart as *const u32).cast_mut().cast::<c_void>();
            let sid = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec() };
            entries.push((header.AceType, header.AceFlags, allowed.Mask, sid));
        }
        let mut text: *mut u16 = ptr::null_mut();
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0);
        let sddl = unsafe { wide_to_string(text) };
        unsafe {
            LocalFree(text.cast());
            LocalFree(descriptor);
        }
        Dacl { protected: control & SE_DACL_PROTECTED != 0, entries, sddl }
    }

    fn sid(text: &str) -> Vec<u8> {
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let mut sid = ptr::null_mut();
        assert_ne!(unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) }, 0);
        let bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec() };
        unsafe { LocalFree(sid) };
        bytes
    }

    #[test]
    fn the_host_folder_and_its_socket_admit_only_this_user() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("host");
        prepare_dir(&dir).unwrap();
        // One entry, allowing this user everything, inherited by what is made inside; nothing
        // inherited from the parent folder.
        const ALLOWED: u8 = 0; // ACCESS_ALLOWED_ACE_TYPE
        const INHERITED_BY_CHILDREN: u8 = 0x1 | 0x2; // OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE
        const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
        let ours = current_user().unwrap();
        let folder = dacl_of(&dir);
        assert!(folder.protected, "{}", folder.sddl);
        assert_eq!(folder.entries, [(ALLOWED, INHERITED_BY_CHILDREN, FILE_ALL_ACCESS, ours.clone())], "{}", folder.sddl);
        // The socket inherits that one entry, and nothing else.
        let socket = dir.join("host.sock");
        let _listener = listen(&socket, || Ok(())).unwrap();
        let inherited = dacl_of(&socket);
        assert_eq!(inherited.entries.len(), 1, "{}", inherited.sddl);
        let (kind, _, mask, sid) = &inherited.entries[0];
        assert_eq!((*kind, *mask, sid), (ALLOWED, FILE_ALL_ACCESS, &ours), "{}", inherited.sddl);
        // A file where the folder should be is refused.
        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(prepare_dir(&file).is_err());
    }

    #[test]
    fn a_peer_running_as_this_user_is_admitted_and_another_user_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("host");
        prepare_dir(&dir).unwrap();
        let socket = dir.join("host.sock");
        let listener = listen(&socket, || Ok(())).unwrap();
        let client = std::thread::spawn(move || {
            let mut stream = Stream::connect(&socket).unwrap();
            stream.write_all(b"hi").unwrap();
            stream
        });
        let (mut accepted, _) = listener.accept().unwrap();
        let mut hi = [0u8; 2];
        accepted.read_exact(&mut hi).unwrap();
        assert_eq!(&hi, b"hi");
        assert_eq!(peer_pid(&accepted), Some(std::process::id()));
        assert!(same_user(&accepted));
        drop(client.join().unwrap());

        // The comparison itself: LocalSystem and Everyone are not us; our own SID is.
        assert!(!is_ours(&sid("S-1-5-18")));
        assert!(!is_ours(&sid("S-1-1-0")));
        assert!(is_ours(&sid(&current_user_string().unwrap())));
        // A process that doesn't exist has no user.
        assert_eq!(process_user(u32::MAX - 3), None);
    }
}
