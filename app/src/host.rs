//! The session host lives in loomfox-host (the CLI starts it too); this is the app's one
//! connection to it.

pub use loomfox_host::*;

/// The app's connection to the session host, made (and the host started) on first use. None
/// when there is no host to use: in tests, in screenshot runs that didn't name a
/// `LOOMFOX_HOST_DIR`, with `LOOMFOX_NO_HOST`, or when it can't be reached (tabs then run their
/// programs themselves, as before).
pub fn shared() -> Option<std::sync::Arc<loomfox_host::client::Host>> {
    static HOST: std::sync::OnceLock<Option<std::sync::Arc<loomfox_host::client::Host>>> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        let named = std::env::var_os("LOOMFOX_HOST_DIR").is_some_and(|dir| !dir.is_empty());
        let screenshot = cfg!(feature = "screenshot") && std::env::var_os("LOOMFOX_SCREENSHOT").is_some();
        if cfg!(test) || std::env::var_os("LOOMFOX_NO_HOST").is_some() || (screenshot && !named) {
            return None;
        }
        let dir = loomfox_host::dir()?;
        match loomfox_host::client::Host::connect_or_start(&dir) {
            Ok(host) => Some(host),
            Err(error) => {
                eprintln!("loomfox: no session host in {} ({error}); tabs end when Loomfox quits", dir.display());
                None
            },
        }
    })
    .clone()
}
