//! The build id, `version+sha[.dirty]`, compiled in as `LOOMFOX_BUILD_ID` ([`crate::BUILD`]):
//! the app and the `loomfox` command built together say the same one, in the session host's
//! handshake too. The bundle script computes it once, passes it here and writes the same string
//! to `Info.plist`, so the app can tell when a different build is installed over it. Without
//! the variable (plain `cargo build`) it is worked out from git here.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=LOOMFOX_BUILD_ID");
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let repo = std::path::Path::new(&manifest).ancestors().nth(2).map(|dir| dir.to_path_buf()).unwrap_or_default();
    let id = std::env::var("LOOMFOX_BUILD_ID").ok().filter(|id| !id.is_empty()).unwrap_or_else(|| {
        // Rebuild when the commit moves.
        let git_dir = repo.join(".git");
        println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
        if let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD"))
            && let Some(reference) = head.trim().strip_prefix("ref: ")
        {
            println!("cargo:rerun-if-changed={}", git_dir.join(reference).display());
        }
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        };
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
        match git(&["rev-parse", "--short=7", "HEAD"]) {
            Some(sha) => {
                let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|out| !out.is_empty());
                format!("{version}+{sha}{}", if dirty { ".dirty" } else { "" })
            },
            None => version,
        }
    });
    println!("cargo:rustc-env=LOOMFOX_BUILD_ID={id}");
}
