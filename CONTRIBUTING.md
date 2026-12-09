# Contributing to Loomfox

Thanks for helping. Loomfox is a Rust desktop app (GPUI) plus a command-line tool, and contributions of
every size are welcome: bug reports, fixes, docs, new agent integrations and features.

## Before you start

- **Small fixes** (a typo, a clear bug with an obvious fix): open a pull request directly.
- **Anything larger** (a feature, a new agent, a change to how files are stored): open an issue first so we
  can agree on the shape before you spend time on it.
- **Security problems**: don't open a public issue. See [SECURITY.md](SECURITY.md).
- **Working with an AI agent?** Point it at [AGENTS.md](AGENTS.md); it holds the same rules in the form agents follow.

## Building

```sh
cargo run -p loomfox-app                     # the app (macOS today; Windows and Linux are in progress)
cargo run -p loomfox -- status               # the loomfox command
cargo test --workspace
cargo clippy --workspace --all-targets       # must show 0 warnings
```

The toolchain is pinned in `rust-toolchain.toml`. Architecture, test tooling and build notes are in
[docs/DEVELOPING.md](docs/DEVELOPING.md).

Point `LOOMFOX_ROOT` at a scratch folder while you develop, so you don't touch your real `~/loomfox`.
Tests use stub agents; they never start real Claude Code or Codex sessions.

## Pull requests

- Keep each pull request to one change, with a test that fails without it.
- `cargo test --workspace` passes and `cargo clippy --workspace --all-targets` shows no warnings.
- Don't run `cargo fmt` over the whole workspace. The project has no rustfmt config, and a full format
  rewrites code you didn't touch. Format only what you changed.
- Platform-specific code goes in the `platform` modules behind one small interface, not scattered `#[cfg]`s.
- Write UI text and docs in plain, short sentences. An AI agent is a **worker** in the product.
- Don't commit anything personal: home-folder paths, real names, emails, keys or tokens.
- If you port code from another project, credit it in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## License

By contributing, you agree that your contributions are licensed under the project's terms: MIT OR
Apache-2.0, at the user's option. The Loomfox name, logo and fox illustrations are trademarks of Digital
Native, CO and are not covered by that license (see [TRADEMARKS.md](TRADEMARKS.md)).
