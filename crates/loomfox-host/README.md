# loomfox-host

The session host for [Loomfox](https://loomfox.si), the desktop app and `loomfox` command for
running teams of AI coding agents.

One background process per user owns your workers' agent terminals, so an agent keeps running when
the app quits or updates, and the next app shows it again. It listens on a private socket, keeps
each session's recent output, and leaves when nothing runs. `loomfox session-host` starts it; this
crate has the host, its client, and how agents are launched.

Most people want the command instead: `cargo install loomfox`.

Source, docs and issues: <https://github.com/loomfoxAI/loomfox>. Licensed under MIT or Apache-2.0.
