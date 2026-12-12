//! The session host lives in loomfox-host (the CLI starts it too); this is the app's one
//! connection to it.

pub use loomfox_host::*;

/// The app's link to the session host, made (and the host started) on first use and made again
/// (starting a host again) when the host goes away. None when there is no host to use: in
/// tests, in screenshot runs that didn't name a `LOOMFOX_HOST_DIR`, or with `LOOMFOX_NO_HOST`
/// (tabs then run their programs themselves, as before).
fn link() -> Option<&'static loomfox_host::client::Link> {
    static LINK: std::sync::OnceLock<Option<loomfox_host::client::Link>> = std::sync::OnceLock::new();
    LINK.get_or_init(|| {
        let named = std::env::var_os("LOOMFOX_HOST_DIR").is_some_and(|dir| !dir.is_empty());
        let screenshot = cfg!(feature = "screenshot") && std::env::var_os("LOOMFOX_SCREENSHOT").is_some();
        if cfg!(test) || std::env::var_os("LOOMFOX_NO_HOST").is_some() || (screenshot && !named) {
            return None;
        }
        Some(loomfox_host::client::Link::new(&loomfox_host::dir()?))
    })
    .as_ref()
}

/// The connection to the session host, if one can be reached now: the host that went away is
/// replaced by a new one (see [`generation`]).
pub fn shared() -> Option<std::sync::Arc<loomfox_host::client::Host>> {
    link()?.get()
}

/// How many hosts this app has connected to: a change means a new host, whose sessions are
/// shown and against which the runs the old one took are settled.
pub fn generation() -> u64 {
    link().map_or(0, loomfox_host::client::Link::generation)
}

/// The pid of the session host answering now, if any (never starts one).
pub fn probe() -> Option<u32> {
    link()?.probe()
}
