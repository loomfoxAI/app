//! The app's side of the session host (see [`super`]).

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use loomfox_term::lanes::{Lane, Priority};
use loomfox_term::{Backend, Feed, GridSize, SpawnSpec, Terminal};
use serde_json::{Value, json};

use crate::server::{Paths, prepare_dir};
use crate::transport::{self, Stream};
use crate::{Frame, Info, VERSION, kind, size_json};

/// How long a request waits for the host's answer.
const REPLY: Duration = Duration::from_secs(5);

type Reply = Sender<Result<Info, String>>;
/// A spawn waiting for its reply: the new terminal's lane, its id once known, and the caller.
type Spawning = (Sender<Fed>, Arc<OnceLock<u64>>, Reply);

/// What a terminal's lane is given, in order.
enum Fed {
    Output(Vec<u8>),
    Replay(Vec<u8>),
    Exited(Option<i32>),
}

/// Starts a terminal's lane: its output is parsed on a thread of its own, so a busy session
/// never holds up another's screen, or this connection's reader ([`loomfox_term::lanes`]).
fn start_lane(mut feed: Feed, lane: Lane) -> Sender<Fed> {
    let (queue, fed) = mpsc::channel::<Fed>();
    std::thread::spawn(move || {
        let mut priority = Priority::default();
        for item in fed {
            let _core = lane.work(&mut priority);
            match item {
                Fed::Output(bytes) => feed.output(&bytes),
                Fed::Replay(bytes) => feed.replay(&bytes),
                Fed::Exited(code) => {
                    feed.exited(code);
                    break;
                },
            }
        }
    });
    queue
}

#[derive(Default)]
struct Routes {
    /// Each session's lane, where its output goes.
    feeds: HashMap<u64, Sender<Fed>>,
    /// Spawns waiting for their `Spawned` reply, by token: the new terminal's lane and id.
    spawning: HashMap<u64, Spawning>,
    lists: VecDeque<Sender<Vec<Info>>>,
    next_token: u64,
    /// The host went away.
    closed: bool,
}

/// A connection to the session host.
pub struct Host {
    out: Mutex<Stream>,
    /// Frames to write, in order, on the writer thread: sending never waits on the socket.
    queue: Sender<Frame>,
    routes: Arc<Mutex<Routes>>,
    pub host_pid: u32,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Host {
    /// Connects to the host in `dir`, starting one (this executable, `session-host`) if none
    /// answers.
    pub fn connect_or_start(dir: &Path) -> io::Result<Arc<Self>> {
        if let Ok(host) = Self::connect(dir) {
            return Ok(host);
        }
        start(dir)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match Self::connect(dir) {
                Ok(host) => return Ok(host),
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Connects to a running host in `dir` and checks it speaks [`VERSION`].
    pub fn connect(dir: &Path) -> io::Result<Arc<Self>> {
        let mut stream = transport::connect(&Paths::new(dir).socket)?;
        stream.set_read_timeout(Some(REPLY))?;
        Frame::json(kind::HELLO, 0, &json!({ "version": VERSION })).write(&mut stream)?;
        let welcome = Frame::read(&mut stream)?
            .filter(|frame| frame.kind == kind::WELCOME)
            .ok_or_else(|| io::Error::other("no welcome from the session host"))?
            .value();
        if welcome["version"].as_u64() != Some(VERSION) {
            return Err(io::Error::other(format!("session host speaks version {}", welcome["version"])));
        }
        stream.set_read_timeout(None)?;
        let routes = Arc::new(Mutex::new(Routes::default()));
        let mut input = io::BufReader::with_capacity(256 << 10, stream.try_clone()?);
        let reader_routes = routes.clone();
        std::thread::spawn(move || {
            while let Ok(Some(frame)) = Frame::read(&mut input) {
                route(&reader_routes, frame);
            }
            let mut routes = lock(&reader_routes);
            routes.closed = true;
            for feed in routes.feeds.values() {
                let _ = feed.send(Fed::Exited(None));
            }
            routes.feeds.clear();
            for (_, _, reply) in routes.spawning.drain().map(|(_, value)| value) {
                let _ = reply.send(Err("the session host went away".into()));
            }
            routes.lists.clear();
        });
        let host_pid = welcome["pid"].as_u64().unwrap_or(0) as u32;
        let (queue, frames) = mpsc::channel::<Frame>();
        let mut writer = stream.try_clone()?;
        std::thread::spawn(move || {
            for frame in frames {
                if frame.write(&mut writer).is_err() {
                    break;
                }
            }
        });
        Ok(Arc::new(Self { out: Mutex::new(stream), queue, routes, host_pid }))
    }

    /// Disconnects: the host keeps the sessions for the next app.
    pub fn close(&self) {
        let _ = lock(&self.out).shutdown(std::net::Shutdown::Both);
    }

    fn send(&self, frame: Frame) -> io::Result<()> {
        self.queue.send(frame).map_err(|_| io::Error::other("the session host went away"))
    }

    /// Input as the terminal itself sends it (not typed), for tests.
    #[cfg(test)]
    pub fn send_input_for_test(&self, id: u64, bytes: &[u8]) {
        let _ = self.send(Frame::new(kind::INPUT, id, bytes.to_vec()));
    }

    /// Types `bytes` into session `id` from a client that attached to it (the CLI's `send`):
    /// this connection takes the input first, and gives it back to the app by disconnecting.
    pub fn type_into(&self, id: u64, bytes: &[u8]) -> io::Result<()> {
        self.send(Frame::new(kind::TAKE, id, Vec::new()))?;
        self.send(Frame::new(kind::INPUT, id, bytes.to_vec()))
    }

    /// Types `bytes` into session `id` on `loomfox`'s behalf, not counted as someone typing. Only
    /// for a host that reports `input_idle_ms` (an older one ignores it).
    pub fn inject(&self, id: u64, bytes: &[u8]) -> io::Result<()> {
        self.send(Frame::new(kind::INJECT, id, bytes.to_vec()))
    }

    /// Ends session `id`'s program, as closing its tab does.
    pub fn kill_session(&self, id: u64) -> io::Result<()> {
        self.send(Frame::new(kind::KILL, id, Vec::new()))
    }

    /// The host's sessions, oldest first.
    pub fn list(&self) -> io::Result<Vec<Info>> {
        let (sender, answer) = mpsc::channel();
        lock(&self.routes).lists.push_back(sender);
        self.send(Frame::new(kind::LIST, 0, Vec::new()))?;
        answer.recv_timeout(REPLY).map_err(|_| io::Error::other("no session list from the session host"))
    }

    /// Starts `spec` in the host, described to later apps by `meta`, and shows it in a new
    /// terminal of `size`.
    pub fn spawn(self: &Arc<Self>, spec: &SpawnSpec, size: GridSize, meta: Value) -> io::Result<(Terminal, Info)> {
        let id = Arc::new(OnceLock::new());
        let lane = Lane::default();
        lane.opened();
        let backend = Arc::new(Remote { host: self.clone(), id: id.clone(), lane: lane.clone() });
        let (terminal_parts, answer, token) = {
            let mut routes = lock(&self.routes);
            if routes.closed {
                return Err(io::Error::other("the session host went away"));
            }
            routes.next_token += 1;
            let token = routes.next_token;
            // The pid is only known from the reply; the terminal is made first so no output is
            // missed, and given the pid below.
            let (terminal, feed) = Terminal::remote(backend, 0, &spec.program, size);
            let (sender, answer) = mpsc::channel();
            routes.spawning.insert(token, (start_lane(feed, lane), id, sender));
            (terminal, answer, token)
        };
        let request = json!({
            "program": spec.program,
            "args": spec.args,
            "cwd": spec.cwd.to_string_lossy(),
            "env": spec.env,
            "size": size_json(size),
            "meta": meta,
        });
        self.send(Frame::json(kind::SPAWN, token, &request))?;
        let info = answer
            .recv_timeout(REPLY)
            .map_err(|_| io::Error::other("no answer from the session host"))?
            .map_err(io::Error::other)?;
        Ok((terminal_parts.with_pid(info.pid), info))
    }

    /// Shows session `info` in a new terminal: its saved output, then what follows.
    pub fn attach(self: &Arc<Self>, info: &Info) -> io::Result<Terminal> {
        let id = Arc::new(OnceLock::from(info.id));
        let lane = Lane::default();
        lane.opened();
        let backend = Arc::new(Remote { host: self.clone(), id, lane: lane.clone() });
        let (mut terminal, feed) = Terminal::remote(backend, info.pid, &info.program, info.size);
        if let Some(code) = info.exited {
            terminal.apply(&loomfox_term::TermEvent::Exited(code));
        }
        lock(&self.routes).feeds.insert(info.id, start_lane(feed, lane));
        self.send(Frame::new(kind::ATTACH, info.id, Vec::new()))?;
        Ok(terminal)
    }
}

fn route(routes: &Mutex<Routes>, frame: Frame) {
    let mut routes = lock(routes);
    match frame.kind {
        kind::SESSIONS => {
            let list = frame.value().as_array().map(|list| list.iter().filter_map(Info::from_json).collect());
            if let Some(sender) = routes.lists.pop_front() {
                let _ = sender.send(list.unwrap_or_default());
            }
        },
        kind::SPAWNED => {
            let Some((feed, id, reply)) = routes.spawning.remove(&frame.id) else { return };
            let value = frame.value();
            match Info::from_json(&value["info"]) {
                Some(info) => {
                    let _ = id.set(info.id);
                    routes.feeds.insert(info.id, feed);
                    let _ = reply.send(Ok(info));
                },
                None => {
                    let error = value["error"].as_str().unwrap_or("the session host could not start it");
                    let _ = reply.send(Err(error.to_string()));
                },
            }
        },
        kind::REPLAY => {
            if let Some(feed) = routes.feeds.get(&frame.id) {
                let _ = feed.send(Fed::Replay(frame.body));
            }
        },
        kind::OUTPUT => {
            if let Some(feed) = routes.feeds.get(&frame.id) {
                let _ = feed.send(Fed::Output(frame.body));
            }
        },
        kind::EXITED => {
            if let Some(feed) = routes.feeds.remove(&frame.id) {
                let _ = feed.send(Fed::Exited(frame.value()["code"].as_i64().map(|code| code as i32)));
            }
        },
        _ => {},
    }
}

/// A terminal's way to its session in the host.
struct Remote {
    host: Arc<Host>,
    /// Set once the host has answered the spawn.
    id: Arc<OnceLock<u64>>,
    /// Its output's lane: typing into it puts it ahead of the others.
    lane: Lane,
}

impl Backend for Remote {
    fn input(&self, bytes: Vec<u8>) {
        if let Some(id) = self.id.get() {
            let _ = self.host.send(Frame::new(kind::INPUT, *id, bytes));
        }
    }

    fn typed(&self, bytes: Vec<u8>) {
        self.lane.typed();
        if let Some(id) = self.id.get() {
            let _ = self.host.send(Frame::new(kind::TAKE, *id, Vec::new()));
            let _ = self.host.send(Frame::new(kind::INPUT, *id, bytes));
        }
    }

    fn resize(&self, size: GridSize) {
        if let Some(id) = self.id.get() {
            let _ = self.host.send(Frame::json(kind::RESIZE, *id, &size_json(size)));
        }
    }

    fn kill(&self) {
        if let Some(id) = self.id.get() {
            lock(&self.host.routes).feeds.remove(id);
            let _ = self.host.send(Frame::new(kind::KILL, *id, Vec::new()));
        }
    }
}

/// Starts `loomfox session-host` for `dir`, in its own session so it outlives this app, with
/// its errors in `host.log`.
fn start(dir: &Path) -> io::Result<()> {
    prepare_dir(dir)?;
    let paths = Paths::new(dir);
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.log)
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("session-host")
        .env("LOOMFOX_HOST_DIR", dir)
        // The app's own update switches mean nothing to the programs the host starts.
        .env_remove("LOOMFOX_UPDATE_AUTO")
        .env_remove("LOOMFOX_UPDATED_FROM")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    let mut child = transport::detach(&mut command).spawn()?;
    // Reap it if it exits at once (another host won the lock); otherwise it lives on alone.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
