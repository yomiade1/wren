//! The named pipe on Windows.
//!
//! - **Name.** `\\.\pipe\Wren-<user SID>-<session>-<hash of the data folder>`: one per
//!   Windows user, sign-in session and data folder, so `--data-dir` copies stay apart.
//! - **One instance.** The app creates the pipe with `FILE_FLAG_FIRST_PIPE_INSTANCE` and a
//!   limit of one instance, and keeps the same handle for its lifetime (clients are served
//!   one after another). Creating it is therefore also the single-instance check: if the
//!   name exists, another copy is running ([`BindError::AlreadyRunning`]), and nobody can
//!   take the name over between two clients.
//! - **Access (S5).** The pipe's owner is set to the current user. Its DACL is protected
//!   (nothing inherited) and has two entries: deny everything to network logons, allow
//!   everything to the current user. Remote clients are rejected outright.
//! - **Checks both ways (S5).** A client refuses a server whose pipe is not owned by the
//!   client's user or that runs in another session. It connects at identification level,
//!   so the server can learn who the client is but cannot act as the client. The server
//!   refuses a client from another session or user, read from the client's own token.
//! - **Deadlines.** Every wait (connect, read, write) is overlapped I/O with a deadline and,
//!   on the server, a stop event so quitting the app interrupts a stuck client at once.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING,
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_SUCCESS, GENERIC_READ,
    GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, RevertToSelf, SecurityIdentification, TokenImpersonationLevel, TokenUser,
    DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_IMPERSONATION_LEVEL, TOKEN_QUERY,
    TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientSessionId,
    GetNamedPipeServerProcessId, GetNamedPipeServerSessionId, ImpersonateNamedPipeClient,
    WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, OpenProcessToken,
    OpenThreadToken, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use wren_core::WrenError;

use crate::{
    decode_reply, decode_request, encode_reply, encode_request, read_message, write_message, Reply,
    Request, IO_DEADLINE, MAX_MESSAGE_BYTES,
};

/// How long a client keeps trying while the app is busy with another client.
pub const CONNECT_WAIT: Duration = Duration::from_secs(6);
/// How long a client waits for the reply. Longer than [`IO_DEADLINE`] because some
/// requests wait for dictation to change state before answering.
pub const REPLY_DEADLINE: Duration = Duration::from_secs(12);

// --- Handles -------------------------------------------------------------------------------

struct Owned(HANDLE);

// SAFETY: a kernel handle may be used and closed from any thread.
unsafe impl Send for Owned {}
// SAFETY: as above; the operations used on shared handles (wait, SetEvent) are thread-safe.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle is owned by this value and closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// A manual-reset event.
struct Event(Owned);

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: no name and no security attributes.
        let h = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(win_io)?;
        Ok(Self(Owned(h)))
    }
}

/// Memory from `LocalAlloc` (security descriptors, SID strings), freed on drop.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by the API that returned it, freed once.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0)));
            }
        }
    }
}

fn win32_code(error: &windows::core::Error) -> u32 {
    let hr = error.code().0 as u32;
    if hr & 0xFFFF_0000 == 0x8007_0000 {
        hr & 0xFFFF
    } else {
        hr
    }
}

fn win_io(error: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(win32_code(&error) as i32)
}

fn last_error() -> u32 {
    windows::core::Error::from_thread().code().0 as u32 & 0xFFFF
}

fn failed(what: &str, error: impl std::fmt::Display) -> WrenError {
    WrenError::IpcFailed {
        reason: format!("{what}: {error}"),
    }
}

fn wide(s: &str) -> HSTRING {
    HSTRING::from(s)
}

// --- Who we are ----------------------------------------------------------------------------

/// The current user's SID (as text) and sign-in session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub sid: String,
    pub session: u32,
}

impl Identity {
    pub fn current() -> Result<Self, WrenError> {
        let mut token = HANDLE::default();
        // SAFETY: the pseudo handle of this process; `token` receives a new handle.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
            .map_err(|e| failed("open process token", e))?;
        let token = Owned(token);
        let sid = token_user(token.0).map_err(|e| failed("read process user", e))?;
        let mut session = 0u32;
        // SAFETY: plain out parameter.
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }
            .map_err(|e| failed("read session", e))?;
        Ok(Self { sid, session })
    }
}

fn sid_string(sid: PSID) -> windows::core::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` is valid for the call; the string is freed by `Local`.
    unsafe { ConvertSidToStringSidW(sid, &mut text) }?;
    let _free = Local(text.0.cast());
    // SAFETY: a NUL-terminated string from the API.
    Ok(unsafe { text.to_string() }.unwrap_or_default())
}

/// The user SID of `token`.
fn token_user(token: HANDLE) -> windows::core::Result<String> {
    let mut needed = 0u32;
    // SAFETY: size query; it fails with ERROR_INSUFFICIENT_BUFFER and sets `needed`.
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` is at least `needed` bytes and 8-byte aligned.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            (buffer.len() * 8) as u32,
            &mut needed,
        )
    }?;
    // SAFETY: the buffer now holds a TOKEN_USER whose SID points inside the buffer.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_string(user.User.Sid)
}

// --- Names ---------------------------------------------------------------------------------

/// The pipe name for one user, session and data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    name: String,
}

impl Scope {
    pub fn for_data_dir(root: &Path) -> Result<Self, WrenError> {
        Ok(Self::with_identity(root, &Identity::current()?))
    }

    fn with_identity(root: &Path, identity: &Identity) -> Self {
        // The same folder must give the same name however it was typed.
        let full = std::fs::canonicalize(root)
            .or_else(|_| std::path::absolute(root))
            .unwrap_or_else(|_| root.to_path_buf());
        let text = full
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_uppercase();
        let hash = Sha256::digest(text.as_bytes());
        let hex: String = hash[..12].iter().map(|b| format!("{b:02x}")).collect();
        Self {
            name: format!(r"\\.\pipe\Wren-{}-{}-{hex}", identity.sid, identity.session),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

// --- Overlapped I/O with deadlines ---------------------------------------------------------

/// Runs one overlapped operation on `handle`, waiting until it completes, `deadline` passes
/// (`TimedOut`) or `stop` is set (`ConnectionAborted`). The operation is cancelled and
/// finished before the `OVERLAPPED` goes away.
fn overlapped(
    handle: HANDLE,
    deadline: Option<Instant>,
    stop: Option<&Event>,
    start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
) -> io::Result<u32> {
    let done = Event::new()?;
    let mut ov = OVERLAPPED {
        hEvent: done.0 .0,
        ..Default::default()
    };
    let ov_ptr: *mut OVERLAPPED = &mut ov;
    if let Err(e) = start(ov_ptr) {
        if win32_code(&e) != ERROR_IO_PENDING.0 {
            return Err(win_io(e));
        }
        let mut waits = vec![done.0 .0];
        if let Some(stop) = stop {
            waits.push(stop.0 .0);
        }
        let ms = deadline.map_or(INFINITE, |d| {
            d.saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(INFINITE - 1)) as u32
        });
        // SAFETY: valid event handles.
        let woke = unsafe { WaitForMultipleObjects(&waits, false, ms) };
        if woke != WAIT_OBJECT_0 {
            let mut n = 0u32;
            // SAFETY: cancel this operation and wait for it to finish, so the kernel no
            // longer refers to `ov` or the caller's buffer when this function returns.
            unsafe {
                let _ = CancelIoEx(handle, Some(ov_ptr));
                if GetOverlappedResult(handle, ov_ptr, &mut n, true).is_ok() {
                    return Ok(n); // it finished just before the cancel
                }
            }
            let kind = if stop.is_some() && woke.0 == WAIT_OBJECT_0.0 + 1 {
                io::ErrorKind::ConnectionAborted
            } else {
                io::ErrorKind::TimedOut
            };
            return Err(io::Error::from(kind));
        }
    }
    let mut n = 0u32;
    // SAFETY: the operation has completed.
    unsafe { GetOverlappedResult(handle, ov_ptr, &mut n, false) }.map_err(win_io)?;
    Ok(n)
}

/// `Read` and `Write` over a pipe handle, bounded by a deadline and an optional stop event.
struct PipeIo<'a> {
    handle: HANDLE,
    deadline: Instant,
    stop: Option<&'a Event>,
}

impl Read for PipeIo<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize);
        let ptr = buf.as_mut_ptr();
        let result = overlapped(self.handle, Some(self.deadline), self.stop, |ov| {
            // SAFETY: `buf` outlives the operation (`overlapped` waits for completion).
            unsafe {
                ReadFile(
                    self.handle,
                    Some(std::slice::from_raw_parts_mut(ptr, len)),
                    None,
                    Some(ov),
                )
            }
        });
        match result {
            Ok(n) => Ok(n as usize),
            // The client closed its end: end of file.
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            Err(e) => Err(e),
        }
    }
}

impl Write for PipeIo<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize);
        let ptr = buf.as_ptr();
        overlapped(self.handle, Some(self.deadline), self.stop, |ov| {
            // SAFETY: `buf` outlives the operation.
            unsafe {
                WriteFile(
                    self.handle,
                    Some(std::slice::from_raw_parts(ptr, len)),
                    None,
                    Some(ov),
                )
            }
        })
        .map(|n| n as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// --- Server --------------------------------------------------------------------------------

/// Why the pipe could not be created.
#[derive(Debug)]
pub enum BindError {
    /// The name exists: another copy of Wren runs for this user, session and data folder.
    AlreadyRunning,
    Failed(WrenError),
}

/// Stops a [`Listener`] from another thread.
#[derive(Clone)]
pub struct Stopper(Arc<Event>);

impl Stopper {
    pub fn stop(&self) {
        // SAFETY: a valid event handle.
        unsafe {
            let _ = SetEvent(self.0 .0 .0);
        }
    }
}

/// The app's end of the pipe.
pub struct Listener {
    pipe: Owned,
    stop: Arc<Event>,
    me: Identity,
    deadline: Duration,
    name: String,
}

/// What the server learned about a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub sid: String,
    pub session: u32,
    /// The level the client allowed. Wren clients always use identification.
    pub identification_only: bool,
}

impl Listener {
    pub fn bind(scope: &Scope) -> Result<Self, BindError> {
        let me = Identity::current().map_err(BindError::Failed)?;
        let sddl = pipe_sddl(&me.sid);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a valid SDDL string; `sd` is freed by `Local`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &wide(&sddl),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .map_err(|e| BindError::Failed(failed("build pipe security", e)))?;
        let _free = Local(sd.0);
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let buffer = MAX_MESSAGE_BYTES as u32;
        // SAFETY: valid name and attributes for the duration of the call.
        let pipe = unsafe {
            CreateNamedPipeW(
                &wide(scope.name()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                buffer,
                buffer,
                0,
                Some(&attributes),
            )
        };
        if pipe == INVALID_HANDLE_VALUE || pipe.is_invalid() {
            let code = last_error();
            return Err(
                if code == ERROR_ACCESS_DENIED.0 || code == ERROR_PIPE_BUSY.0 {
                    BindError::AlreadyRunning
                } else {
                    BindError::Failed(failed(
                        "create pipe",
                        io::Error::from_raw_os_error(code as i32),
                    ))
                },
            );
        }
        let stop = Event::new().map_err(|e| BindError::Failed(failed("create event", e)))?;
        Ok(Self {
            pipe: Owned(pipe),
            stop: Arc::new(stop),
            me,
            deadline: IO_DEADLINE,
            name: scope.name().to_owned(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Shorter deadlines, for tests.
    pub fn set_deadline(&mut self, deadline: Duration) {
        self.deadline = deadline;
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(Arc::clone(&self.stop))
    }

    /// The pipe's owner, access list and integrity label in SDDL, for tests and diagnostics.
    pub fn security(&self) -> Result<String, WrenError> {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: valid handle; `sd` is freed by `Local`.
        let status = unsafe {
            GetSecurityInfo(
                self.pipe.0,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&mut sd),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(failed("read pipe security", status.0));
        }
        let _free = Local(sd.0);
        let mut text = PWSTR::null();
        // SAFETY: `sd` is valid; the string is freed by `Local`.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
                &mut text,
                None,
            )
        }
        .map_err(|e| failed("format pipe security", e))?;
        let _text = Local(text.0.cast());
        // SAFETY: NUL-terminated string from the API.
        Ok(unsafe { text.to_string() }.unwrap_or_default())
    }

    /// Serves clients one at a time until stopped. `handler` gets every request from a
    /// verified client and returns the reply. Untrusted or broken clients are dropped
    /// without an answer (and logged).
    pub fn serve(&self, mut handler: impl FnMut(Request, &Peer) -> Reply) {
        loop {
            match self.accept() {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    tracing::warn!(code = error.code(), %error, "pipe accept failed");
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            }
            let outcome = self.exchange(&mut handler);
            // SAFETY: valid pipe handle; ends this client's connection.
            unsafe {
                let _ = DisconnectNamedPipe(self.pipe.0);
            }
            match outcome {
                Err(WrenError::Cancelled) => return,
                Err(error) => tracing::warn!(code = error.code(), %error, "pipe client dropped"),
                Ok(()) => {}
            }
        }
    }

    /// Waits for a client. `Ok(false)` when stopped.
    fn accept(&self) -> Result<bool, WrenError> {
        let pipe = self.pipe.0;
        let result = overlapped(pipe, None, Some(&self.stop), |ov| {
            // SAFETY: valid pipe handle and OVERLAPPED.
            unsafe { ConnectNamedPipe(pipe, Some(ov)) }
        });
        match result {
            Ok(_) => Ok(true),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED.0 as i32) => Ok(true),
            // A client connected and left before we looked: start over.
            Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA.0 as i32) => {
                // SAFETY: valid pipe handle.
                unsafe {
                    let _ = DisconnectNamedPipe(pipe);
                }
                self.accept()
            }
            Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => Ok(false),
            Err(e) => Err(failed("wait for client", e)),
        }
    }

    fn io(&self) -> PipeIo<'_> {
        PipeIo {
            handle: self.pipe.0,
            deadline: Instant::now() + self.deadline,
            stop: Some(&self.stop),
        }
    }

    fn exchange(&self, handler: &mut impl FnMut(Request, &Peer) -> Reply) -> Result<(), WrenError> {
        let line = read_message(&mut self.io())?;
        // Who the client is can be read once it has sent something.
        let peer = self.peer()?;
        if peer.session != self.me.session {
            return Err(WrenError::IpcUntrusted {
                reason: format!(
                    "client in session {}, server in {}",
                    peer.session, self.me.session
                ),
            });
        }
        if peer.sid != self.me.sid {
            return Err(WrenError::IpcUntrusted {
                reason: "client runs as another user".to_owned(),
            });
        }
        let reply = match decode_request(&line) {
            Ok(request) => {
                tracing::info!(request = request.name(), "pipe request");
                handler(request, &peer)
            }
            Err(error) => Reply::ok("unknown", "", false).failed(&error),
        };
        write_message(&mut self.io(), &encode_reply(&reply))?;
        // Let the client read the reply and close its end before disconnecting, or the
        // reply would be thrown away. A client that never closes is cut off at the deadline.
        let mut rest = [0u8; 64];
        let mut io = self.io();
        while matches!(io.read(&mut rest), Ok(n) if n > 0) {}
        Ok(())
    }

    /// Reads the connected client's session and user (from its token, by impersonating it
    /// at the level it allowed) and the impersonation level.
    fn peer(&self) -> Result<Peer, WrenError> {
        let mut session = 0u32;
        // SAFETY: valid pipe handle, plain out parameter.
        unsafe { GetNamedPipeClientSessionId(self.pipe.0, &mut session) }
            .map_err(|e| failed("read client session", e))?;
        // SAFETY: impersonation is undone by the guard on every path.
        unsafe { ImpersonateNamedPipeClient(self.pipe.0) }
            .map_err(|e| failed("identify client", e))?;
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                // SAFETY: ends the impersonation started above on this thread.
                unsafe {
                    let _ = RevertToSelf();
                }
            }
        }
        let revert = Revert;
        let mut token = HANDLE::default();
        // SAFETY: the impersonation token of this thread, opened as the process itself.
        unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token) }
            .map_err(|e| failed("open client token", e))?;
        drop(revert);
        let token = Owned(token);
        let sid = token_user(token.0).map_err(|e| failed("read client user", e))?;
        let mut level = SECURITY_IMPERSONATION_LEVEL::default();
        let mut size = 0u32;
        // SAFETY: `level` is the size given.
        unsafe {
            GetTokenInformation(
                token.0,
                TokenImpersonationLevel,
                Some((&mut level as *mut SECURITY_IMPERSONATION_LEVEL).cast()),
                std::mem::size_of::<SECURITY_IMPERSONATION_LEVEL>() as u32,
                &mut size,
            )
        }
        .map_err(|e| failed("read client impersonation level", e))?;
        Ok(Peer {
            sid,
            session,
            identification_only: level.0 <= SecurityIdentification.0,
        })
    }
}

/// Owner: the user. DACL, protected: deny network logons, allow the user. Mandatory label:
/// medium integrity, no read or write from below, so a sandboxed (low-integrity) program
/// running as the same user cannot connect at all, not even to hold the pipe busy.
fn pipe_sddl(sid: &str) -> String {
    format!("O:{sid}D:P(D;;GA;;;NU)(A;;GA;;;{sid})S:(ML;;NWNR;;;ME)")
}

// --- Client --------------------------------------------------------------------------------

/// Sends `request` to the running app for this data folder and returns its reply.
///
/// [`WrenError::AppNotRunning`] when no copy is running, [`WrenError::IpcUntrusted`] when
/// whatever holds the name is not Wren running as this user in this session.
pub fn send(scope: &Scope, request: &Request) -> Result<Reply, WrenError> {
    let me = Identity::current()?;
    let pipe = connect(scope, CONNECT_WAIT)?;
    let server_pid = verify_server(pipe.0, &me)?;
    if matches!(request, Request::Show | Request::Open { .. }) {
        // Let the app bring its window to the front; Windows would otherwise refuse it,
        // because this process, not the app, was the one the person started.
        // SAFETY: plain call.
        unsafe {
            let _ = AllowSetForegroundWindow(server_pid);
        }
    }
    let mut io = PipeIo {
        handle: pipe.0,
        deadline: Instant::now() + IO_DEADLINE,
        stop: None,
    };
    write_message(&mut io, &encode_request(request))?;
    io.deadline = Instant::now() + REPLY_DEADLINE;
    let line = read_message(&mut io)?;
    decode_reply(&line)
}

fn connect(scope: &Scope, wait: Duration) -> Result<Owned, WrenError> {
    let name = wide(scope.name());
    let give_up = Instant::now() + wait;
    loop {
        // SAFETY: valid name; identification level only (S5).
        let result = unsafe {
            CreateFileW(
                &name,
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        };
        let error = match result {
            Ok(handle) => return Ok(Owned(handle)),
            Err(e) => e,
        };
        let code = win32_code(&error);
        if code == ERROR_FILE_NOT_FOUND.0 {
            return Err(WrenError::AppNotRunning);
        }
        if code == ERROR_ACCESS_DENIED.0 {
            return Err(WrenError::IpcUntrusted {
                reason: "the pipe does not admit this user".to_owned(),
            });
        }
        if code != ERROR_PIPE_BUSY.0 {
            return Err(failed("connect", error));
        }
        let left = give_up.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(WrenError::IpcFailed {
                reason: "the app stayed busy with another request".to_owned(),
            });
        }
        // SAFETY: valid name.
        unsafe {
            let _ = WaitNamedPipeW(PCWSTR(name.as_ptr()), left.as_millis().max(1) as u32);
        }
    }
}

/// Checks that the server end is owned by this user and runs in this session; returns its
/// process ID.
fn verify_server(pipe: HANDLE, me: &Identity) -> Result<u32, WrenError> {
    let mut owner = PSID::default();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: valid handle; `owner` points into `sd`, which `Local` frees after use.
    let status = unsafe {
        GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut sd),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(failed("read server owner", status.0));
    }
    let _free = Local(sd.0);
    let owner = sid_string(owner).map_err(|e| failed("read server owner", e))?;
    if owner != me.sid {
        return Err(WrenError::IpcUntrusted {
            reason: "the pipe belongs to another user".to_owned(),
        });
    }
    let mut session = 0u32;
    // SAFETY: valid handle, out parameter.
    unsafe { GetNamedPipeServerSessionId(pipe, &mut session) }
        .map_err(|e| failed("read server session", e))?;
    if session != me.session {
        return Err(WrenError::IpcUntrusted {
            reason: format!("server in session {session}, client in {}", me.session),
        });
    }
    let mut pid = 0u32;
    // SAFETY: valid handle, out parameter.
    unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) }
        .map_err(|e| failed("read server process", e))?;
    Ok(pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    fn scope() -> (tempfile::TempDir, Scope) {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let scope = Scope::for_data_dir(dir.path()).unwrap_or_else(|e| panic!("{e}"));
        (dir, scope)
    }

    fn bind(scope: &Scope) -> Listener {
        Listener::bind(scope).unwrap_or_else(|e| panic!("bind: {e:?}"))
    }

    /// Serves on a thread; returns the stopper and the peers seen.
    fn serve(listener: Listener) -> (Stopper, mpsc::Receiver<Peer>, thread::JoinHandle<()>) {
        let stopper = listener.stopper();
        let (tx, rx) = mpsc::channel();
        let join = thread::spawn(move || {
            listener.serve(|request, peer| {
                let _ = tx.send(peer.clone());
                Reply::ok(request.name(), "summary", false)
            })
        });
        (stopper, rx, join)
    }

    /// Connects without sending anything, like a stuck client.
    fn raw_client(scope: &Scope) -> Owned {
        connect(scope, Duration::from_secs(2)).unwrap_or_else(|e| panic!("connect: {e}"))
    }

    #[test]
    fn names_depend_on_user_session_and_folder() {
        let me = Identity {
            sid: "S-1-5-21-1".into(),
            session: 1,
        };
        let a = Scope::with_identity(Path::new(r"C:\Data\Wren"), &me);
        let b = Scope::with_identity(Path::new(r"c:\data\wren\"), &me);
        assert_eq!(a, b, "case and trailing separator do not matter");
        let other_dir = Scope::with_identity(Path::new(r"C:\Data\Other"), &me);
        let other_user = Scope::with_identity(
            Path::new(r"C:\Data\Wren"),
            &Identity {
                sid: "S-1-5-21-2".into(),
                session: 1,
            },
        );
        let other_session = Scope::with_identity(
            Path::new(r"C:\Data\Wren"),
            &Identity {
                sid: "S-1-5-21-1".into(),
                session: 2,
            },
        );
        assert_ne!(a, other_dir);
        assert_ne!(a, other_user);
        assert_ne!(a, other_session);
        assert!(a.name().starts_with(r"\\.\pipe\Wren-S-1-5-21-1-1-"));
    }

    #[test]
    fn round_trip_with_verified_identification_level_peer() {
        let (_dir, scope) = scope();
        let (stop, peers, join) = serve(bind(&scope));
        let reply = send(&scope, &Request::Status).unwrap_or_else(|e| panic!("{e}"));
        assert!(reply.ok);
        assert_eq!(reply.state, "status");
        let peer = peers
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("{e}"));
        let me = Identity::current().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(peer.sid, me.sid);
        assert_eq!(peer.session, me.session);
        assert!(
            peer.identification_only,
            "client must not allow impersonation"
        );
        // A second request on a fresh connection works too.
        let again = send(&scope, &Request::Start).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(again.state, "start");
        stop.stop();
        let _ = join.join();
    }

    #[test]
    fn pipe_is_owned_by_the_user_and_denies_the_network() {
        let (_dir, scope) = scope();
        let listener = bind(&scope);
        let sddl = listener.security().unwrap_or_else(|e| panic!("{e}"));
        let me = Identity::current().unwrap_or_else(|e| panic!("{e}"));
        // SDDL writes some well-known accounts as aliases: the built-in Administrator
        // (RID 500, as on CI runners) is `LA`.
        let mut names = vec![me.sid.clone()];
        if me.sid.ends_with("-500") {
            names.push("LA".to_owned());
        }
        assert!(
            names.iter().any(|n| sddl.starts_with(&format!("O:{n}D:"))),
            "{sddl}"
        );
        assert!(sddl.contains("D:P"), "DACL must be protected: {sddl}");
        assert!(sddl.contains(";;;NU)") && sddl.contains("(D;"), "{sddl}");
        assert_eq!(sddl.matches("(A;").count(), 1, "one allow entry: {sddl}");
        // Medium integrity label, no read or write from a lower level.
        assert!(sddl.contains("(ML;;NWNR;;;ME)"), "{sddl}");
        assert!(
            names.iter().any(|n| sddl.contains(&format!(";;;{n})"))),
            "{sddl}"
        );
    }

    #[test]
    fn second_bind_reports_already_running() {
        let (_dir, scope) = scope();
        let _first = bind(&scope);
        assert!(matches!(
            Listener::bind(&scope),
            Err(BindError::AlreadyRunning)
        ));
    }

    #[test]
    fn nothing_running_is_reported() {
        let (_dir, scope) = scope();
        assert!(matches!(
            send(&scope, &Request::Status),
            Err(WrenError::AppNotRunning)
        ));
    }

    // Legacy regression check "IPC read timeout closes idle client and permits next connection".
    #[test]
    fn idle_client_is_cut_off_and_the_next_one_served() {
        let (_dir, scope) = scope();
        let mut listener = bind(&scope);
        listener.set_deadline(Duration::from_millis(150));
        let (stop, _peers, join) = serve(listener);
        let idle = raw_client(&scope);
        let started = Instant::now();
        // The server drops the idle client after its deadline: our read then sees the end.
        let mut io = PipeIo {
            handle: idle.0,
            deadline: Instant::now() + Duration::from_secs(5),
            stop: None,
        };
        let mut buf = [0u8; 8];
        let n = io.read(&mut buf);
        assert!(
            matches!(n, Ok(0)) || n.is_err(),
            "server should have disconnected: {n:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(idle);
        let reply = send(&scope, &Request::Status).unwrap_or_else(|e| panic!("{e}"));
        assert!(reply.ok);
        stop.stop();
        let _ = join.join();
    }

    // Legacy regression check "IPC cancellation interrupts a connected read".
    #[test]
    fn stopping_interrupts_a_connected_read() {
        let (_dir, scope) = scope();
        let (stop, _peers, join) = serve(bind(&scope)); // 5 s deadline
        let _idle = raw_client(&scope);
        thread::sleep(Duration::from_millis(150));
        let started = Instant::now();
        stop.stop();
        let _ = join.join();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "stop took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn stopping_interrupts_waiting_for_a_client() {
        let (_dir, scope) = scope();
        let (stop, _peers, join) = serve(bind(&scope));
        thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        stop.stop();
        let _ = join.join();
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn oversized_request_gets_no_reply() {
        let (_dir, scope) = scope();
        let (stop, peers, join) = serve(bind(&scope));
        let client = raw_client(&scope);
        let mut io = PipeIo {
            handle: client.0,
            deadline: Instant::now() + Duration::from_secs(5),
            stop: None,
        };
        // More than the limit, no newline. The server stops reading at the limit and drops us.
        let _ = io.write_all(&vec![b'a'; MAX_MESSAGE_BYTES + 10]);
        let mut buf = [0u8; 16];
        let n = io.read(&mut buf);
        assert!(matches!(n, Ok(0)) || n.is_err(), "{n:?}");
        assert!(peers.try_recv().is_err(), "handler must not run");
        drop(client);
        assert!(send(&scope, &Request::Status).is_ok());
        stop.stop();
        let _ = join.join();
    }

    #[test]
    fn malformed_request_gets_an_error_reply() {
        let (_dir, scope) = scope();
        let (stop, peers, join) = serve(bind(&scope));
        let client = raw_client(&scope);
        let mut io = PipeIo {
            handle: client.0,
            deadline: Instant::now() + Duration::from_secs(5),
            stop: None,
        };
        write_message(&mut io, r#"{"v":1,"cmd":"format_disk"}"#).unwrap_or_else(|e| panic!("{e}"));
        let line = read_message(&mut io).unwrap_or_else(|e| panic!("{e}"));
        let reply = decode_reply(&line).unwrap_or_else(|e| panic!("{e}"));
        assert!(!reply.ok);
        assert_eq!(reply.error.map(|f| f.code), Some("ipc_failed".to_owned()));
        assert!(peers.try_recv().is_err(), "handler must not run");
        stop.stop();
        let _ = join.join();
    }
}
