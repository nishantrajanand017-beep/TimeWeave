//! Local named pipe between the browser host and the app.
//!
//! Hardening:
//! * The pipe's DACL grants access only to the current user (and SYSTEM).
//! * `PIPE_REJECT_REMOTE_CLIENTS`: no access over the network.
//! * The server is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so it fails
//!   instead of joining a pipe another process created first.
//! * Each side checks the other side's executable path
//!   (`GetNamedPipeClientProcessId` / `GetNamedPipeServerProcessId`) against
//!   the expected path: only the app's own executable can talk to it.
//! * Messages are single JSON lines of bounded size; a connection that sends
//!   an oversized line is closed.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError,
    HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{open_process, process_path, wide};

/// Largest request or reply line.
pub const MAX_LINE_BYTES: usize = 64 * 1024;
/// Concurrent connections served (Chrome runs one host per extension port).
const MAX_CONNECTIONS: usize = 4;
const BUFFER: u32 = 64 * 1024;

/// Pipe name for the current user.
pub fn pipe_name(suffix: &str) -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(64)
        .collect();
    format!(r"\\.\pipe\digital-time-machine.{suffix}.{user}")
}

/// String form of the current user's SID.
fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: out-pointer to a local HANDLE.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0_u8; 256];
    let mut needed = 0_u32;
    // SAFETY: buf capacity passed; token is a valid handle closed below.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            u32::try_from(buf.len()).unwrap_or(0),
            &raw mut needed,
        )
    };
    // SAFETY: token came from OpenProcessToken.
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success buf starts with a TOKEN_USER; read unaligned.
    let user: TOKEN_USER = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: user.User.Sid points into buf, which is alive here.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &raw mut out) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `out` is a NUL-terminated string allocated by LocalAlloc.
    let s = unsafe {
        let mut len = 0;
        while *out.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(out, len));
        LocalFree(out.cast());
        s
    };
    Ok(s)
}

/// Security descriptor allowing only the current user and SYSTEM.
struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is immutable after creation and freed once on drop.
unsafe impl Send for Descriptor {}

/// A pipe handle moved to the server thread.
struct PendingPipe(HANDLE);

// SAFETY: a pipe HANDLE is a kernel object reference usable from any thread.
unsafe impl Send for PendingPipe {}

impl Descriptor {
    fn current_user_only() -> io::Result<Self> {
        let sddl = wide(&format!("D:P(A;;GA;;;{})(A;;GA;;;SY)", current_user_sid()?));
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: sddl is NUL-terminated; sd receives a LocalAlloc'd descriptor.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &raw mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(sd))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}

fn exe_of(pid: u32) -> Option<PathBuf> {
    open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
        .and_then(|h| process_path(&h))
        .map(PathBuf::from)
}

fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .to_lowercase()
    };
    norm(a) == norm(b)
}

fn create_instance(name: &[u16], first: bool, sd: &Descriptor) -> io::Result<HANDLE> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
        lpSecurityDescriptor: sd.0,
        bInheritHandle: 0,
    };
    let flags = PIPE_ACCESS_DUPLEX
        | if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    // SAFETY: name is NUL-terminated; sa lives for the call.
    let h = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            flags,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            u32::try_from(MAX_CONNECTIONS + 1).unwrap_or(1),
            BUFFER,
            BUFFER,
            0,
            &raw const sa,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(h)
    }
}

/// Handles one request line and returns one reply line (no newline).
pub type Handler = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// A running pipe server. Stops when dropped.
pub struct PipeServer {
    name: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for PipeServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipeServer")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

fn serve_connection(file: File, handler: &Handler) {
    let Ok(mut writer) = file.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(file);
    loop {
        let mut line = Vec::new();
        match reader
            .by_ref()
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.last() != Some(&b'\n') {
            return; // oversized or truncated: drop the connection
        }
        let text = String::from_utf8_lossy(&line);
        let mut reply = handler(text.trim_end());
        reply.retain(|c| c != '\n' && c != '\r');
        reply.push('\n');
        if writer
            .write_all(reply.as_bytes())
            .and_then(|()| writer.flush())
            .is_err()
        {
            return;
        }
    }
}

impl PipeServer {
    /// Serve `name`. Only clients whose executable is `allowed_client` are
    /// accepted. Fails if the pipe already exists.
    pub fn start(name: &str, allowed_client: PathBuf, handler: Handler) -> io::Result<Self> {
        let sd = Descriptor::current_user_only()?;
        let wname = wide(name);
        let first = PendingPipe(create_instance(&wname, true, &sd)?);
        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicUsize::new(0));
        let stop2 = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("dtm-browser-pipe".into())
            .spawn(move || {
                let first = first;
                let mut pending = first.0;
                loop {
                    // SAFETY: pending is a valid pipe handle owned by this loop.
                    let ok = unsafe { ConnectNamedPipe(pending, std::ptr::null_mut()) };
                    // SAFETY: reads the calling thread's last error.
                    let connected = ok != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                    // SAFETY: pending is a valid handle; ownership moves into File.
                    let conn = unsafe { File::from_raw_handle(pending.cast::<c_void>()) };
                    if stop2.load(Ordering::SeqCst) {
                        return;
                    }
                    let mut pid = 0_u32;
                    // SAFETY: valid pipe handle, out-pointer to a local.
                    let have_pid =
                        unsafe { GetNamedPipeClientProcessId(pending, &raw mut pid) } != 0;
                    let allowed = connected
                        && have_pid
                        && exe_of(pid).is_some_and(|exe| same_file(&exe, &allowed_client));
                    let busy = active.load(Ordering::SeqCst) >= MAX_CONNECTIONS;
                    if allowed && !busy {
                        let handler = Arc::clone(&handler);
                        let active2 = Arc::clone(&active);
                        active.fetch_add(1, Ordering::SeqCst);
                        let spawned = std::thread::Builder::new()
                            .name("dtm-browser-conn".into())
                            .spawn(move || {
                                serve_connection(conn, &handler);
                                active2.fetch_sub(1, Ordering::SeqCst);
                            });
                        if spawned.is_err() {
                            active.fetch_sub(1, Ordering::SeqCst);
                        }
                    } else {
                        drop(conn);
                    }
                    match create_instance(&wname, false, &sd) {
                        Ok(h) => pending = h,
                        Err(_) => return,
                    }
                }
            })?;
        Ok(Self {
            name: name.to_owned(),
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Unblock ConnectNamedPipe with a throwaway connection.
        let _ = open_raw(&self.name);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open_raw(name: &str) -> io::Result<File> {
    let wname = wide(name);
    for _ in 0..3 {
        // SAFETY: wname is NUL-terminated; no security attributes or template.
        let h = unsafe {
            CreateFileW(
                wname.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            // SAFETY: h is a freshly opened handle; File takes ownership.
            return Ok(unsafe { File::from_raw_handle(h.cast::<c_void>()) });
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_PIPE_BUSY.cast_signed()) {
            return Err(err);
        }
        // SAFETY: wname is NUL-terminated.
        unsafe { WaitNamedPipeW(wname.as_ptr(), 1_000) };
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "pipe busy"))
}

/// Connect to `name` and check that the server is `expected_server`.
pub fn connect(name: &str, expected_server: &Path) -> io::Result<File> {
    use std::os::windows::io::AsRawHandle;
    let file = open_raw(name)?;
    let mut pid = 0_u32;
    // SAFETY: file holds a valid pipe client handle.
    let ok = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle().cast(), &raw mut pid) };
    if ok == 0 || !exe_of(pid).is_some_and(|exe| same_file(&exe, expected_server)) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the pipe server is not the expected application",
        ));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};

    use super::*;

    fn unique(tag: &str) -> String {
        pipe_name(&format!("test-{tag}-{}", std::process::id()))
    }

    fn request(file: &File, line: &str) -> io::Result<String> {
        let mut w = file.try_clone()?;
        w.write_all(format!("{line}\n").as_bytes())?;
        let mut reply = String::new();
        BufReader::new(file.try_clone()?).read_line(&mut reply)?;
        Ok(reply.trim_end().to_owned())
    }

    #[test]
    fn round_trip_between_the_same_executable() {
        let me = std::env::current_exe().unwrap();
        let name = unique("ok");
        let _server =
            PipeServer::start(&name, me.clone(), Arc::new(|l: &str| format!("echo:{l}"))).unwrap();
        let client = connect(&name, &me).unwrap();
        assert_eq!(request(&client, "hello").unwrap(), "echo:hello");
        assert_eq!(request(&client, "again").unwrap(), "echo:again");
    }

    #[test]
    fn second_server_on_the_same_name_fails() {
        let me = std::env::current_exe().unwrap();
        let name = unique("dup");
        let _a = PipeServer::start(&name, me.clone(), Arc::new(|_: &str| String::new())).unwrap();
        assert!(PipeServer::start(&name, me, Arc::new(|_: &str| String::new())).is_err());
    }

    #[test]
    fn clients_from_other_executables_are_refused() {
        let me = std::env::current_exe().unwrap();
        let name = unique("other");
        let other = PathBuf::from(r"C:\Windows\System32\notepad.exe");
        let _server = PipeServer::start(&name, other, Arc::new(|l: &str| l.to_owned())).unwrap();
        let client = connect(&name, &me).unwrap();
        assert!(
            request(&client, "hi").map_or(true, |r| r.is_empty()),
            "server hangs up"
        );
    }

    #[test]
    fn client_refuses_an_unexpected_server() {
        let me = std::env::current_exe().unwrap();
        let name = unique("srv");
        let _server = PipeServer::start(&name, me, Arc::new(|l: &str| l.to_owned())).unwrap();
        let err = connect(&name, Path::new(r"C:\Windows\System32\notepad.exe")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn oversized_lines_close_the_connection() {
        let me = std::env::current_exe().unwrap();
        let name = unique("big");
        let _server =
            PipeServer::start(&name, me.clone(), Arc::new(|l: &str| l.len().to_string())).unwrap();
        let client = connect(&name, &me).unwrap();
        let big = "x".repeat(MAX_LINE_BYTES + 10);
        assert!(request(&client, &big).map_or(true, |r| r.is_empty()));
    }

    #[test]
    fn no_server_means_connect_fails() {
        let me = std::env::current_exe().unwrap();
        assert!(connect(&unique("none"), &me).is_err());
    }
}
