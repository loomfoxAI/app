//! Lanes: every agent's output is read and parsed on threads of its own, so a busy agent never
//! holds up another one, or the one someone is typing into.
//!
//! When many agents print at once (a build log, a test run, a long diff), lanes would take
//! every core and leave the agents' own work with none. So at most [`CORES`] lanes work at a
//! time in each process, and they run at macOS's utility priority (often on the efficiency
//! cores). The lane someone typed into in the last few seconds skips both: it never waits, and
//! it runs at the interactive priority.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How many lanes work at once, per process, besides the one being typed into: the session
/// host reads with 2 and the app parses with 2, so a flood takes about 4 cores at most. More
/// was no faster on macOS (its terminal layer is one lock) and cost more CPU.
pub const CORES: usize = 2;

/// A lane counts as being typed into for this long after its last key.
const TYPING: Duration = Duration::from_secs(5);

/// One agent's lane.
#[derive(Clone, Default)]
pub struct Lane {
    /// When it was last typed into: milliseconds since [`epoch`], plus one; 0 is never.
    typed: Arc<AtomicU64>,
    /// Just opened: its next piece of work (the screen so far, or a new program's first output)
    /// skips the queue, so a tab opened during a flood shows at once.
    opened: Arc<AtomicBool>,
}

impl Lane {
    /// Someone typed into this lane's terminal.
    pub fn typed(&self) {
        self.typed.store(now(), Ordering::Relaxed);
    }

    /// Someone opened this lane's terminal (started it, or attached to it to see it): its next
    /// piece of work comes first instead of waiting behind other lanes' floods. Only that one,
    /// so eight agents started together are still held to the [`CORES`] once they flood.
    pub fn opened(&self) {
        self.opened.store(true, Ordering::Relaxed);
    }

    /// Whether someone typed into it in the last few seconds.
    pub fn interactive(&self) -> bool {
        let at = self.typed.load(Ordering::Relaxed);
        at != 0 && now().saturating_sub(at) < TYPING.as_millis() as u64
    }

    /// Call before each piece of work on this lane's thread: waits for one of the
    /// [`CORES`] unless the lane is being typed into, and sets the thread's priority to match.
    /// The work holds the core until the returned permit drops.
    pub fn work(&self, priority: &mut Priority) -> Option<Permit> {
        let interactive = self.opened.swap(false, Ordering::Relaxed) || self.interactive();
        priority.set(interactive);
        (!interactive).then(|| gate().enter())
    }
}

/// The priority a lane's thread last asked for, so it only asks again when it changes.
#[derive(Default)]
pub struct Priority(Option<bool>);

impl Priority {
    fn set(&mut self, interactive: bool) {
        if self.0 != Some(interactive) {
            self.0 = Some(interactive);
            set_thread_priority(interactive);
        }
    }
}

#[cfg(target_os = "macos")]
fn set_thread_priority(interactive: bool) {
    let class = if interactive { libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE } else { libc::qos_class_t::QOS_CLASS_UTILITY };
    // SAFETY: sets the calling thread's own QoS class; a failure only leaves it as it was.
    unsafe {
        libc::pthread_set_qos_class_self_np(class, 0);
    }
}

#[cfg(not(target_os = "macos"))]
fn set_thread_priority(_interactive: bool) {}

/// The cores lanes share in this process.
struct Gate {
    busy: Mutex<usize>,
    freed: Condvar,
    cores: usize,
}

/// A core held by one piece of lane work; freed when dropped.
pub struct Permit(&'static Gate);

impl Gate {
    fn enter(&'static self) -> Permit {
        let mut busy = self.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while *busy >= self.cores {
            busy = self.freed.wait(busy).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *busy += 1;
        Permit(self)
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut busy = self.0.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *busy -= 1;
        self.0.freed.notify_one();
    }
}

fn gate() -> &'static Gate {
    static GATE: OnceLock<Gate> = OnceLock::new();
    GATE.get_or_init(|| {
        let available = std::thread::available_parallelism().map_or(CORES, usize::from);
        Gate { busy: Mutex::new(0), freed: Condvar::new(), cores: CORES.min(available).max(1) }
    })
}

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn now() -> u64 {
    epoch().elapsed().as_millis() as u64 + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Tests that take every permit at once hold this, so two of them can't each take one permit
    /// and wait forever for the other's (the app never holds more than one permit per thread).
    fn whole_gate() -> std::sync::MutexGuard<'static, ()> {
        static WHOLE: Mutex<()> = Mutex::new(());
        WHOLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn at_most_cores_lanes_work_at_once() {
        let _whole = whole_gate();
        let working = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..CORES * 3)
            .map(|_| {
                let (working, most) = (working.clone(), most.clone());
                std::thread::spawn(move || {
                    let lane = Lane::default();
                    let mut priority = Priority::default();
                    for _ in 0..20 {
                        let _permit = lane.work(&mut priority);
                        let now = working.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(1));
                        working.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|thread| thread.join().unwrap());
        let most = most.load(Ordering::SeqCst);
        assert!(most <= gate().cores, "{most} lanes worked at once");
        // Side by side: with nobody else in the gate, every core's permit is granted at once.
        let held: Vec<Permit> = (0..gate().cores).map(|_| gate().enter()).collect();
        assert_eq!(held.len(), gate().cores);
    }

    #[test]
    fn the_lane_being_typed_into_never_waits() {
        let _whole = whole_gate();
        let held: Vec<Permit> = (0..gate().cores).map(|_| gate().enter()).collect();
        let lane = Lane::default();
        lane.typed();
        assert!(lane.interactive());
        let started = Instant::now();
        assert!(lane.work(&mut Priority::default()).is_none(), "a typed-into lane holds no core");
        assert!(started.elapsed() < Duration::from_millis(50));
        drop(held);
        assert!(!Lane::default().interactive(), "a lane nobody typed into isn't interactive");
    }

    #[test]
    fn a_lane_just_opened_skips_the_queue_once() {
        let _whole = whole_gate();
        let held: Vec<Permit> = (0..gate().cores).map(|_| gate().enter()).collect();
        let lane = Lane::default();
        lane.opened();
        assert!(lane.work(&mut Priority::default()).is_none(), "its first screen holds no core");
        assert!(!lane.interactive(), "opening it isn't typing into it");
        drop(held);
        assert!(lane.work(&mut Priority::default()).is_some(), "after that it takes its turn");
    }
}
