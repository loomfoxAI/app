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

## CPU

```sh
./cpu.sh 5   # writes cpu.csv; run 0 is a warm-up
```

- **CPU to start**: CPU seconds used by the same processes in their first 60 s.
- **CPU while idle**: their average use of one core from 60 s to 120 s with no input.

`cpu-2026-12-04.csv`: median CPU to start 0.62 s vs 8.36 s; idle 0.55 % vs 2.90 %. Orca's idle CPU is almost all in its main process. It found update 1.4.287 at launch; its shared download folder was unchanged during the runs, but update checks may still count toward its idle number.
