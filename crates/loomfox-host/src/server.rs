//! `loomfox session-host`: owns the PTYs (see [`super`]).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use loomfox_agents::session::{self, SessionEvent};
use loomfox_term::{HostPty, SpawnSpec};
use serde_json::{Value, json};

use crate::{Frame, Info, RING, VERSION, kind, size_from};

/// How long the host stays with no program running and no app connected.
const IDLE: Duration = Duration::from_secs(600);
/// After a hang-up, how long a program gets before it is killed.
const KILL_GRACE: Duration = Duration::from_secs(2);

struct Session {
    info: Info,
    ring: VecDeque<u8>,
    /// Gone once the program has exited.
    pty: Option<HostPty>,
    input: Option<File>,
    /// Clients that see this session's output.
    watchers: Vec<(u64, Sender<Frame>)>,
    /// The one client whose input and resizes reach the program: the last to attach or to be
    /// typed into. Others only watch, so a query is answered once, not by every app.
    active: Option<u64>,
    /// Closed by the app: forget it once the program is gone.
    killed: bool,
    /// Claude Code's "trust this folder" prompt was seen and recorded as Needs you.
    trust_asked: bool,
    /// When someone last typed into it. Typing arrives as `TAKE` then `INPUT` from one client;
    /// an `INPUT` alone is the terminal answering the program's queries.
    last_typed: Instant,
    /// The same, as a wall-clock time (None until someone types), to compare with turn ends.
    typed_at: Option<std::time::SystemTime>,
    /// The client whose `TAKE` was its last frame for this session: its next `INPUT` is typing.
    taking: Option<u64>,
    /// Output so far (a count of reads) and when the last came: the choice watcher looks at a
    /// screen once it has changed and settled ([`watch_choices`]).
    output_seq: u64,
    last_output: Instant,
    /// What the watcher last looked at: the output count and the session file's mtime.
    checked: (u64, Option<std::time::SystemTime>),
}

#[derive(Default)]
struct State {
    sessions: BTreeMap<u64, Session>,
    next_id: u64,
    next_client: u64,
    clients: HashMap<u64, Sender<Frame>>,
    /// When the last app left (or the host started).
    alone_since: Option<Instant>,
    /// Where sessions' skill plugins are made ([`loomfox_core::session_skills`]): each is removed
    /// when its session ends.
    skills: PathBuf,
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The host's files in `dir`.
pub struct Paths {
    pub socket: PathBuf,
    pub pid: PathBuf,
    pub lock: PathBuf,
    pub log: PathBuf,
}

impl Paths {
    pub fn new(dir: &Path) -> Self {
        Self {
            socket: dir.join("host.sock"),
            pid: dir.join("host.pid"),
            lock: dir.join("host.lock"),
            log: dir.join("host.log"),
        }
    }
}

/// Makes `dir` (0700) if needed and refuses one that isn't a real folder of ours.
pub fn prepare_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    if !meta.is_dir() || meta.uid() != uid {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not our folder", dir.display())));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Runs the host in `dir` until it has been idle for [`IDLE`] (`LOOMFOX_HOST_IDLE_SECS`).
/// Returns at once if another host holds the lock.
pub fn run(dir: &Path) -> io::Result<()> {
    prepare_dir(dir)?;
    let paths = Paths::new(dir);
    let lock_file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&paths.lock)?;
    // SAFETY: flock on a descriptor we own; it is released when the process exits.
    if unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(());
    }
    // No session runs yet: what a crashed host left of their skill plugins goes, before the
    // socket appears, so nothing can connect (and no launch can count on the host) mid-sweep.
    let skills = loomfox_core::session_skills::scratch(dir);
    loomfox_core::session_skills::sweep(&skills);
    // The socket is bound under a scratch name, made 0600 and only then moved into place, so
    // nobody ever sees host.sock with the umask's mode, and host.pid is there once it is.
    let fresh = paths.socket.with_extension("sock.new");
    let _ = fs::remove_file(&fresh);
    let listener = UnixListener::bind(&fresh)?;
    fs::set_permissions(&fresh, fs::Permissions::from_mode(0o600))?;
    fs::write(&paths.pid, format!("{}\n", std::process::id()))?;
    fs::rename(&fresh, &paths.socket)?;
    let idle = std::env::var("LOOMFOX_HOST_IDLE_SECS")
        .ok()
        .and_then(|secs| secs.parse().ok())
        .map(Duration::from_secs)
        .unwrap_or(IDLE);
    let state: Shared = Arc::new(Mutex::new(State { alone_since: Some(Instant::now()), skills, ..State::default() }));
    listener.set_nonblocking(true)?;
    {
        let state = state.clone();
        std::thread::spawn(move || watch_choices(&state));
    }
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if !same_user(&stream) {
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let state = state.clone();
                std::thread::spawn(move || serve(stream, state));
            },
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            },
            Err(error) => eprintln!("loomfox host: accept: {error}"),
        }
        let state = lock(&state);
        let running = state.sessions.values().any(|session| session.info.exited.is_none());
        if !running && state.alone_since.is_some_and(|since| since.elapsed() >= idle) {
            break;
        }
    }
    let _ = fs::remove_file(&paths.socket);
    let _ = fs::remove_file(&paths.pid);
    Ok(())
}

/// Whether the peer runs as this user.
#[cfg(not(target_os = "linux"))]
fn same_user(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: getpeereid writes two ids for a connected socket we own.
    let ok = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } == 0;
    // SAFETY: geteuid has no preconditions.
    ok && uid == unsafe { libc::geteuid() }
}

/// Whether the peer runs as this user (Linux has SO_PEERCRED instead of getpeereid).
#[cfg(target_os = "linux")]
fn same_user(stream: &UnixStream) -> bool {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED writes one ucred of `len` bytes for a connected socket we own.
    let ok = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    } == 0;
    // SAFETY: geteuid has no preconditions.
    ok && cred.uid == unsafe { libc::geteuid() }
}

/// One app: frames in on this thread, frames out on a writer thread.
fn serve(stream: UnixStream, state: Shared) {
    let Ok(mut out) = stream.try_clone() else { return };
    let (sender, frames) = mpsc::channel::<Frame>();
    let writer = std::thread::spawn(move || {
        for frame in frames {
            if frame.write(&mut out).is_err() {
                break;
            }
        }
        let _ = out.shutdown(std::net::Shutdown::Both);
    });
    let client = {
        let mut state = lock(&state);
        state.next_client += 1;
        let client = state.next_client;
        state.clients.insert(client, sender.clone());
        state.alone_since = None;
        client
    };
    let mut input = stream;
    while let Ok(Some(frame)) = Frame::read(&mut input) {
        handle(&state, client, &sender, frame);
    }
    {
        let mut state = lock(&state);
        state.clients.remove(&client);
        for session in state.sessions.values_mut() {
            session.watchers.retain(|(watcher, _)| *watcher != client);
            if session.active == Some(client) {
                session.active = session.watchers.last().map(|(watcher, _)| *watcher);
            }
        }
        if state.clients.is_empty() {
            state.alone_since = Some(Instant::now());
        }
    }
    drop(sender);
    let _ = writer.join();
}

fn handle(state: &Shared, client: u64, sender: &Sender<Frame>, frame: Frame) {
    match frame.kind {
        kind::HELLO => {
            let welcome = json!({ "version": VERSION, "pid": std::process::id() });
            let _ = sender.send(Frame::json(kind::WELCOME, 0, &welcome));
        },
        kind::LIST => {
            let list: Vec<Value> = lock(state)
                .sessions
                .values()
                .map(|session| {
                    let idle = session.last_typed.elapsed().as_millis().min(u64::MAX as u128) as u64;
                    let typed_at = session
                        .typed_at
                        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |at| at.as_millis().min(u64::MAX as u128) as u64);
                    Info { input_idle_ms: Some(idle), last_input_ms: Some(typed_at), ..session.info.clone() }.to_json()
                })
                .collect();
            let _ = sender.send(Frame::json(kind::SESSIONS, 0, &Value::Array(list)));
        },
        kind::SPAWN => spawn(state, client, sender, frame.id, &frame.value()),
        kind::ATTACH => attach(state, client, sender, frame.id),
        kind::TAKE => {
            if let Some(session) = lock(state).sessions.get_mut(&frame.id)
                && session.watchers.iter().any(|(watcher, _)| *watcher == client)
            {
                session.active = Some(client);
                session.taking = Some(client);
            }
        },
        kind::INPUT => {
            let input = lock(state)
                .sessions
                .get_mut(&frame.id)
                .filter(|session| session.active == Some(client))
                .and_then(|session| {
                    if session.taking == Some(client) {
                        session.taking = None;
                        session.last_typed = Instant::now();
                        session.typed_at = Some(std::time::SystemTime::now());
                    }
                    session.input.as_ref()?.try_clone().ok()
                });
            if let Some(mut input) = input {
                let _ = input.write_all(&frame.body);
            }
        },
        kind::INJECT => {
            let input = lock(state)
                .sessions
                .get_mut(&frame.id)
                .filter(|session| session.watchers.iter().any(|(watcher, _)| *watcher == client))
                .and_then(|session| {
                    session.active = Some(client);
                    session.input.as_ref()?.try_clone().ok()
                });
            if let Some(mut input) = input {
                let _ = input.write_all(&frame.body);
            }
        },
        kind::RESIZE => {
            if let Some(size) = size_from(&frame.value()) {
                let mut state = lock(state);
                if let Some(session) = state.sessions.get_mut(&frame.id)
                    && session.active == Some(client)
                {
                    session.info.size = size;
                    if let Some(pty) = session.pty.as_mut() {
                        pty.resize(size);
                    }
                }
            }
        },
        kind::KILL => kill(state, frame.id),
        _ => {},
    }
}

/// Starts a program; `token` names the request in the `Spawned` reply, which comes before any
/// of its output. The asking app watches it from the start.
fn spawn(state: &Shared, client: u64, sender: &Sender<Frame>, token: u64, request: &Value) {
    let reply = |value: Value| {
        let _ = sender.send(Frame::json(kind::SPAWNED, token, &value));
    };
    let Some(spec) = spec_from(request) else {
        return reply(json!({ "error": "bad spawn request" }));
    };
    let size = size_from(&request["size"]).unwrap_or_default();
    let pty = match HostPty::spawn(&spec, size) {
        Ok(pty) => pty,
        Err(error) => return reply(json!({ "error": error.to_string() })),
    };
    let (Ok(output), Ok(input)) = (pty.file(), pty.file()) else {
        return reply(json!({ "error": "could not open the terminal" }));
    };
    let pid = pty.pid();
    let mut guard = lock(state);
    guard.next_id += 1;
    let id = guard.next_id;
    let info =
        Info { id, pid, program: spec.program.clone(), size, exited: None, meta: request["meta"].clone(), input_idle_ms: None, last_input_ms: None };
    reply(json!({ "info": info.to_json() }));
    guard.sessions.insert(
        id,
        Session {
            info,
            ring: VecDeque::new(),
            pty: Some(pty),
            input: Some(input),
            watchers: vec![(client, sender.clone())],
            active: Some(client),
            killed: false,
            trust_asked: false,
            last_typed: Instant::now(),
            typed_at: None,
            taking: None,
            output_seq: 0,
            last_output: Instant::now(),
            checked: (0, None),
        },
    );
    drop(guard);
    let reader = {
        let state = state.clone();
        std::thread::spawn(move || pump(&state, id, output))
    };
    let state = state.clone();
    std::thread::spawn(move || wait(&state, id, pid, reader));
}

fn spec_from(request: &Value) -> Option<SpawnSpec> {
    let strings = |value: &Value| -> Option<Vec<String>> {
        value.as_array()?.iter().map(|item| item.as_str().map(str::to_string)).collect()
    };
    let env = request["env"]
        .as_object()?
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
        .collect();
    Some(SpawnSpec {
        program: request["program"].as_str()?.to_string(),
        args: strings(&request["args"])?,
        cwd: PathBuf::from(request["cwd"].as_str()?),
        env,
        title: None,
    })
}

/// Copies the program's output into the ring and to the watching apps.
fn pump(state: &Shared, id: u64, mut output: File) {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let n = match output.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            // EIO once the program and everything it started have closed the terminal.
            Err(_) => break,
        };
        let bytes = &buffer[..n];
        let mut state = lock(state);
        let Some(session) = state.sessions.get_mut(&id) else { break };
        session.ring.extend(bytes);
        session.output_seq += 1;
        session.last_output = Instant::now();
        let over = session.ring.len().saturating_sub(RING);
        session.ring.drain(..over);
        session.watchers.retain(|(_, watcher)| watcher.send(Frame::new(kind::OUTPUT, id, bytes.to_vec())).is_ok());
        // Claude Code's and Codex's first-run trust prompts come before any hook can say so:
        // the session shows as Needs you. Loomfox never answers them.
        let file = session.info.meta["session"].as_str().map(PathBuf::from);
        let asked = if session.trust_asked || file.is_none() { None } else { asks_trust(session.ring.make_contiguous()) };
        if let Some(detail) = asked {
            session.trust_asked = true;
            drop(state);
            if let Some(path) = file {
                let detail = Some(detail.to_string());
                let status = SessionEvent::Status { status: loomfox_agents::SessionStatus::NeedsYou, detail };
                let _ = loomfox_agents::session::append(&path, status);
            }
        }
    }
}

/// What a session at Claude Code's trust prompt says it needs.
pub const TRUST_DETAIL: &str = "Claude Code asks you to trust this folder once";
/// What a session at Codex's trust prompt says it needs. Answering it writes ~/.codex; a
/// project trusted in Loomfox never shows it (`worker::codex_trust_args`).
pub const CODEX_TRUST_DETAIL: &str =
    "Codex asks you to trust this folder once. Trust this project in Loomfox to let its workers start unattended.";

/// Which agent's workspace trust prompt `output` (a terminal's raw output) shows, as what the
/// session needs. Escape sequences and spacing are dropped first: the screen is drawn with
/// cursor moves between words.
pub fn asks_trust(output: &[u8]) -> Option<&'static str> {
    let mut text = String::with_capacity(output.len());
    let mut chars = String::from_utf8_lossy(output).into_owned();
    chars.retain(|c| c != '\r');
    let mut iter = chars.chars().peekable();
    while let Some(c) = iter.next() {
        if c == '\u{1b}' {
            // CSI: ESC [ params final; OSC: ESC ] ... BEL or ESC \; others: one more char.
            match iter.next() {
                Some('[') => {
                    for next in iter.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                },
                Some(']') => {
                    while let Some(next) = iter.next() {
                        if next == '\u{7}' || (next == '\u{1b}' && iter.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                },
                _ => {},
            }
            continue;
        }
        if !c.is_whitespace() {
            text.push(c);
        }
    }
    if text.contains("Yes,Itrustthisfolder") {
        Some(TRUST_DETAIL)
    } else if text.contains("Trustthisfolder?") && text.contains("Trustandcontinue") {
        Some(CODEX_TRUST_DETAIL)
    } else {
        None
    }
}

/// Waits for the program to exit, then records it: in the session, to the watching apps, and
/// as the exit line of the tab's session file.
fn wait(state: &Shared, id: u64, pid: u32, reader: std::thread::JoinHandle<()>) {
    let mut status = 0;
    let code = loop {
        // SAFETY: waitpid on our own child, writing its status into a local.
        let waited = unsafe { libc::waitpid(pid as i32, &mut status, 0) };
        if waited == pid as i32 {
            break if libc::WIFEXITED(status) { Some(libc::WEXITSTATUS(status)) } else { None };
        }
        if waited < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break None;
        }
    };
    // Let the last output arrive first (it can't once nothing holds the terminal open, but a
    // background job may keep it open: don't wait for that).
    let deadline = Instant::now() + Duration::from_millis(300);
    while !reader.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let (pty, session_file, skills) = {
        let mut state = lock(state);
        let Some(session) = state.sessions.get_mut(&id) else { return };
        session.info.exited = Some(code);
        session.input = None;
        let exited = json!({ "code": code });
        session.watchers.retain(|(_, watcher)| watcher.send(Frame::json(kind::EXITED, id, &exited)).is_ok());
        let file = session.info.meta["session"].as_str().map(PathBuf::from);
        let pty = session.pty.take();
        if session.killed {
            state.sessions.remove(&id);
        }
        (pty, file, state.skills.clone())
    };
    // Dropping the PTY closes it (the program is already reaped).
    drop(pty);
    if let Some(path) = session_file {
        if let Err(error) = session::append(&path, SessionEvent::Exit { code }) {
            eprintln!("loomfox host: could not write {}: {error}", path.display());
        }
        // The session's skill plugin, if it had one, is named after its session file.
        if let Some(id) = path.file_stem() {
            loomfox_core::session_skills::remove(&skills, &id.to_string_lossy());
        }
    }
}

/// Ends a session: hangs up on a running program (then kills it if it stays), or forgets an
/// exited one.
fn kill(state: &Shared, id: u64) {
    let pid = {
        let mut state = lock(state);
        let Some(session) = state.sessions.get_mut(&id) else { return };
        if session.info.exited.is_some() {
            state.sessions.remove(&id);
            return;
        }
        session.killed = true;
        session.info.pid
    };
    signal_group(pid, libc::SIGHUP);
    let state = state.clone();
    std::thread::spawn(move || {
        std::thread::sleep(KILL_GRACE);
        if lock(&state).sessions.get(&id).is_some_and(|session| session.info.exited.is_none()) {
            signal_group(pid, libc::SIGKILL);
        }
    });
}

/// Signals the program's process group (it leads its own session).
fn signal_group(pid: u32, signal: i32) {
    // SAFETY: kill only sends a signal.
    unsafe {
        if libc::kill(-(pid as i32), signal) != 0 {
            libc::kill(pid as i32, signal);
        }
    }
}

/// Replays the session's output to `client`, then streams it; the program is told to redraw
/// (SIGWINCH), since a screen rebuilt from the last 2 MB may be partial.
fn attach(state: &Shared, client: u64, sender: &Sender<Frame>, id: u64) {
    let group = {
        let mut state = lock(state);
        let Some(session) = state.sessions.get_mut(&id) else {
            let _ = sender.send(Frame::json(kind::EXITED, id, &json!({ "code": null, "gone": true })));
            return;
        };
        session.watchers.retain(|(watcher, _)| *watcher != client);
        let (front, back) = session.ring.as_slices();
        let _ = sender.send(Frame::new(kind::REPLAY, id, [front, back].concat()));
        if let Some(code) = session.info.exited {
            let _ = sender.send(Frame::json(kind::EXITED, id, &json!({ "code": code })));
            None
        } else {
            session.watchers.push((client, sender.clone()));
            session.active = Some(client);
            session.pty.as_ref().and_then(HostPty::foreground_group)
        }
    };
    if let Some(group) = group {
        // SAFETY: kill only sends a signal.
        unsafe { libc::kill(-group, libc::SIGWINCH) };
    }
}

/// How often the choice watcher looks, and how long output must be quiet before it does.
const WATCH_EVERY: Duration = Duration::from_secs(1);
const SETTLED: Duration = Duration::from_millis(400);

/// Marks a session Needs you while its screen shows a choice (Claude Code's permission dialog,
/// Codex's command approval), and back to what it was once the choice is gone. Codex says nothing
/// when it asks, and a Claude Code dialog can come after its turn ended, so neither would show
/// otherwise. A screen is looked at once its output has changed and settled, or when the session
/// file changed (a status update), never answered.
fn watch_choices(state: &Shared) {
    loop {
        std::thread::sleep(WATCH_EVERY);
        let due: Vec<(PathBuf, Info, Vec<u8>)> = {
            let mut state = lock(state);
            state
                .sessions
                .values_mut()
                .filter(|session| session.pty.is_some())
                .filter_map(|session| {
                    let file = PathBuf::from(session.info.meta["session"].as_str()?);
                    let mtime = fs::metadata(&file).and_then(|meta| meta.modified()).ok();
                    let output = session.output_seq != session.checked.0 && session.last_output.elapsed() >= SETTLED;
                    if !output && mtime == session.checked.1 {
                        return None;
                    }
                    session.checked = (session.output_seq, mtime);
                    Some((file, session.info.clone(), session.ring.iter().copied().collect()))
                })
                .collect()
        };
        for (file, info, output) in due {
            mark_choice(&file, &screen_text(&info, &output));
        }
    }
}

/// The screen `output` draws, as text: replayed into a terminal of the session's size that
/// answers nothing.
fn screen_text(info: &Info, output: &[u8]) -> String {
    struct Mute;
    impl loomfox_term::Backend for Mute {
        fn input(&self, _: Vec<u8>) {}
        fn resize(&self, _: loomfox_term::GridSize) {}
        fn kill(&self) {}
    }
    let (terminal, mut feed) = loomfox_term::Terminal::remote(Arc::new(Mute), info.pid, &info.program, info.size);
    feed.replay(output);
    terminal.snapshot().text()
}

/// Records Needs you for a choice on `screen`, or takes it back once the choice is gone.
pub(crate) fn mark_choice(file: &Path, screen: &str) {
    let records = session::read(file).unwrap_or_default();
    if records.iter().any(|record| matches!(record.event, SessionEvent::Exit { .. })) {
        return;
    }
    let statuses: Vec<(loomfox_agents::SessionStatus, Option<String>)> = records
        .iter()
        .filter_map(|record| match &record.event {
            SessionEvent::Status { status, detail } => Some((*status, detail.clone())),
            _ => None,
        })
        .collect();
    let agent = records.iter().find_map(|record| match &record.event {
        SessionEvent::Start { agent, .. } => Some(agent.as_str()),
        _ => None,
    });
    let latest = statuses.last();
    let choice = crate::wake::shows_choice(screen);
    let asking = latest.is_some_and(|(status, detail)| {
        *status == loomfox_agents::SessionStatus::NeedsYou && detail.as_deref().is_some_and(crate::wake::is_asking)
    });
    let event = if choice && latest.is_none_or(|(status, _)| *status != loomfox_agents::SessionStatus::NeedsYou) {
        SessionEvent::Status {
            status: loomfox_agents::SessionStatus::NeedsYou,
            detail: Some(crate::wake::asking_detail(agent.unwrap_or_default()).to_string()),
        }
    } else if !choice && asking {
        // Back to what it was before it asked: Ready after a dialog that came at the end of a
        // turn (so waiting mail can go in), Working mid-turn.
        let before = statuses.iter().rev().skip(1).find(|(_, detail)| !detail.as_deref().is_some_and(crate::wake::is_asking));
        SessionEvent::Status { status: before.map_or(loomfox_agents::SessionStatus::Working, |(status, _)| *status), detail: None }
    } else {
        return;
    };
    let _ = session::append(file, event);
}

#[cfg(test)]
mod trust_tests {
    use super::{CODEX_TRUST_DETAIL, TRUST_DETAIL, asks_trust};

    #[test]
    fn claude_codes_trust_prompt_is_seen_through_its_drawing() {
        // Drawn with colours and cursor moves between the words, the way Claude Code draws it.
        let drawn = "\x1b[2J\x1b[1;1H Quick safety check\r\n \x1b[36m❯\x1b[39m No, exit\r\n   \x1b[1mYes,\x1b[1CI\x1b[1Ctrust\x1b[1Cthis\x1b[22m folder and its repository\r\n\x1b]0;claude\x07";
        assert_eq!(asks_trust(drawn.as_bytes()), Some(TRUST_DETAIL));
        assert_eq!(asks_trust(b"I trust this folder, said nobody\r\n"), None);
        assert_eq!(asks_trust("\x1b[1mWelcome to Claude Code\x1b[22m".as_bytes()), None);
    }

    #[test]
    fn codexs_trust_prompt_is_seen_too() {
        // As Codex 0.174 draws it.
        let drawn = "\x1b[2J  Folder access\r\n  /tmp/repo\r\n  \x1b[1mTrust this folder?\x1b[22m Codex can read, edit, and run files here.\r\n  Your trust decision will be saved.\r\n\x1b[36m›\x1b[39m 1. Trust\x1b[1Cand\x1b[1Ccontinue\r\n  2. Back to Agent Command Center\r\n  enter continue · esc back · ⌃c quit\r\n";
        assert_eq!(asks_trust(drawn.as_bytes()), Some(CODEX_TRUST_DETAIL));
        assert_eq!(asks_trust(b"Should I trust this folder? I said trust and continue.\r\n"), None);
    }
}

#[cfg(test)]
mod choice_tests {
    use super::mark_choice;
    use crate::wake::{ASKING, CODEX_ASKING};
    use loomfox_agents::SessionStatus;
    use loomfox_agents::session::{self, SessionEvent, append};
    use std::time::{Duration, Instant};

    const CODEX_DIALOG: &str = "  Would you like to run the following command?\n  $ loomfox task create --project desk --title \"Readme\"\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for commands that start with `loomfox task create` (p)\n  3. No, and tell Codex what to do differently (esc)\n  Press enter to confirm or esc to cancel\n";
    const CODEX_PROMPT: &str = "• Working (9s • esc to interrupt)\n\n› Ask Codex to do anything\n  gpt-6-luna high · ~/repo\n";

    fn start(file: &std::path::Path, agent: &str) {
        append(file, SessionEvent::Start {
            session: "s".into(),
            agent: agent.into(),
            fox: None,
            company: None,
            project: None,
            worktree: "/tmp".into(),
            task: None,
            cmd: agent.into(),
        })
        .unwrap();
    }

    fn latest(file: &std::path::Path) -> (Option<SessionStatus>, Option<String>) {
        let records = session::read(file).unwrap();
        let detail = records.iter().rev().find_map(|record| match &record.event {
            SessionEvent::Status { detail, .. } => Some(detail.clone()),
            _ => None,
        });
        (session::latest_status(&records), detail.flatten())
    }

    #[test]
    fn a_choice_on_screen_is_needs_you_until_it_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        // Codex, Ready from a notify that came mid-turn, then asking to run a command.
        let file = dir.path().join("codex.jsonl");
        start(&file, "codex");
        append(&file, SessionEvent::Status { status: SessionStatus::Ready, detail: Some("{\"title\":\"x\"}".into()) }).unwrap();
        mark_choice(&file, CODEX_DIALOG);
        assert_eq!(latest(&file), (Some(SessionStatus::NeedsYou), Some(CODEX_ASKING.into())));
        let count = session::read(&file).unwrap().len();
        mark_choice(&file, CODEX_DIALOG);
        assert_eq!(session::read(&file).unwrap().len(), count, "not written twice");
        // Answered: back to what it was.
        mark_choice(&file, CODEX_PROMPT);
        assert_eq!(latest(&file), (Some(SessionStatus::Ready), None));
        mark_choice(&file, CODEX_PROMPT);
        assert_eq!(latest(&file), (Some(SessionStatus::Ready), None));

        // Claude Code mid-turn: Working, a permission dialog, then Working again.
        let file = dir.path().join("claude.jsonl");
        start(&file, "claude");
        append(&file, SessionEvent::Status { status: SessionStatus::Working, detail: None }).unwrap();
        mark_choice(&file, " Do you want to make this edit to README.md?\n ❯ 1. Yes\n   2. Yes, allow all edits\n   3. No\n");
        assert_eq!(latest(&file), (Some(SessionStatus::NeedsYou), Some(ASKING.into())));
        mark_choice(&file, "⏺ Editing…\n────\n❯ \n");
        assert_eq!(latest(&file).0, Some(SessionStatus::Working));

        // Needs you for another reason (a trust prompt) is left alone either way.
        let file = dir.path().join("trust.jsonl");
        start(&file, "codex");
        append(&file, SessionEvent::Status { status: SessionStatus::NeedsYou, detail: Some(super::CODEX_TRUST_DETAIL.into()) }).unwrap();
        let count = session::read(&file).unwrap().len();
        mark_choice(&file, CODEX_DIALOG);
        mark_choice(&file, CODEX_PROMPT);
        assert_eq!(session::read(&file).unwrap().len(), count);
    }

    /// End to end on a host in this process: a stand-in Codex shows a command approval and the
    /// session turns Needs you on its own, with no mail and no hook; answered, it's back.
    #[test]
    fn the_host_marks_a_codex_approval_needs_you_within_seconds() {
        use crate::client::Host;
        use loomfox_term::GridSize;
        use loomfox_term::SpawnSpec;
        use serde_json::json;

        let tmp = tempfile::Builder::new().prefix("lfc").tempdir_in("/tmp").unwrap();
        let host_dir = tmp.path().join("h");
        let run_dir = host_dir.clone();
        std::thread::spawn(move || super::run(&run_dir).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !host_dir.join("host.sock").exists() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let file = tmp.path().join("s.jsonl");
        start(&file, "codex");
        append(&file, SessionEvent::Status { status: SessionStatus::Ready, detail: None }).unwrap();
        let app = Host::connect(&host_dir).unwrap();
        let script = "sleep 1; printf '  Would you like to run the following command?\\n\\342\\200\\272 1. Yes, proceed (y)\\n  2. No, and tell Codex what to do differently (esc)\\n  Press enter to confirm or esc to cancel\\n'; \
                      read answer; printf '\\033[2J\\033[H\\342\\200\\272 Ask Codex to do anything\\n'; sleep 30";
        let spec = SpawnSpec { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], cwd: std::env::temp_dir(), ..Default::default() };
        let (terminal, _) = app.spawn(&spec, GridSize::default(), json!({ "session": file })).unwrap();
        let shown = Instant::now();
        while latest(&file).0 != Some(SessionStatus::NeedsYou) {
            assert!(shown.elapsed() < Duration::from_secs(6), "never marked Needs you: {:?}", latest(&file));
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(latest(&file).1.as_deref(), Some(CODEX_ASKING));
        terminal.write(b"1\r".to_vec());
        let answered = Instant::now();
        while latest(&file).0 != Some(SessionStatus::Ready) {
            assert!(answered.elapsed() < Duration::from_secs(6), "still Needs you after the answer");
            std::thread::sleep(Duration::from_millis(50));
        }
        terminal.kill();
    }
}
