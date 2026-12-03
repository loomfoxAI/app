# Launch and memory benchmark

Compares Loomfox with Orca on the same Mac, each app in its own fresh profile, without touching a copy you already have open.

```sh
swiftc -O firstwin.swift -o firstwin   # times launch → first on-screen window
cp -R ../target/release/Loomfox.app .  # the build to measure
cp -R <a LOOMFOX_ROOT folder> fixture  # e.g. one made by scripts/fixture.sh
./bench.sh 5                            # writes results.csv; run 0 is a warm-up
./detail.sh                             # per-process memory at 10, 20 and 40 s
```

- **Memory**: sum of `footprint` physical footprint over every app process (Orca: main, helpers, renderer, crashpad, terminal host; Loomfox: app and session host), 60 s after launch, when the launch-time graphics memory has been released. Shells and agents aren't counted.
- **Launch**: time from exec to a window of at least 400×300 owned by the app.
- Orca runs with `--user-data-dir=<scratch>` and is stopped with SIGKILL, so its updater never installs anything.

`results-2026-12-04.csv` (MacBook Pro M3 Max, macOS 26.2, Loomfox 0.1.0 at 364d3db, Orca 1.4.286): median memory 101 MB vs 763 MB, median time to window 0.57 s vs 1.76 s.
