#!/usr/bin/env python3
"""Writes the update progress file a running Loomfox shows in its Update card.

  update-status.py write STATUS STAGE DONE TOTAL MESSAGE BUILD_ID BUNDLE
  cargo build --message-format=json-render-diagnostics | update-status.py cargo STATUS LOG BUILD_ID BUNDLE

The file is JSON: {stage, done, total, message, build_id, bundle, updated, units}. `units` is the
number of compiler artifacts the last finished build reported; the next build uses it as its
total (0 on the first build: the app shows an indeterminate bar). The file is written 0600 to a
temporary file in the same folder and renamed into place.
"""

import json
import os
import sys
import tempfile
import threading
import time

MAX_MESSAGE = 200


def previous(path):
    try:
        with open(path) as file:
            data = json.load(file)
        units = data.get("units", 0)
        return units if isinstance(units, int) and 0 <= units < 1_000_000 else 0
    except (OSError, ValueError):
        return 0


def write(path, stage, done, total, message, build_id, bundle, units=None):
    folder = os.path.dirname(path)
    os.makedirs(folder, mode=0o700, exist_ok=True)
    data = {
        "stage": stage,
        "done": int(done),
        "total": int(total),
        "message": message[:MAX_MESSAGE],
        "build_id": build_id,
        "bundle": bundle,
        "updated": int(time.time()),
        "units": previous(path) if units is None else int(units),
    }
    fd, temp = tempfile.mkstemp(dir=folder, prefix=".update-", suffix=".json")
    try:
        with os.fdopen(fd, "w") as file:
            json.dump(data, file)
            file.flush()
            os.fsync(file.fileno())
        os.chmod(temp, 0o600)
        os.replace(temp, path)
    except BaseException:
        os.unlink(temp)
        raise


def package_name(package_id):
    """The crate in a cargo package id: `registry+https://...#serde@1.0.219` or `path+file:///.../app#loomfox@0.1.0`."""
    fragment = package_id.rpartition("#")[2]
    name = fragment.partition("@")[0] if "@" in fragment else package_id.rpartition("/")[2].partition("#")[0]
    return name if name and all(ch.isalnum() or ch in "_-" for ch in name) else ""


def cargo(path, log, build_id, bundle):
    """Counts compiler artifacts on stdin against the last build's count.

    The file is rewritten at most four times a second, from a timer, so a burst of up-to-date
    crates followed by one long compile still shows where the build is.
    """
    total = previous(path)
    state = {"done": 0, "message": ""}
    lock = threading.Lock()
    stop = threading.Event()

    def flush():
        written = None
        while not stop.wait(0.25):
            with lock:
                current = (state["done"], state["message"])
            if current != written:
                written = current
                done, message = current
                write(path, "building", done, max(total, done) if total else 0, message, build_id, bundle)

    timer = threading.Thread(target=flush, daemon=True)
    timer.start()
    with open(log, "a") as out:
        for line in sys.stdin:
            try:
                message = json.loads(line)
            except ValueError:
                out.write(line)
                continue
            reason = message.get("reason")
            if reason == "compiler-artifact":
                name = package_name(message.get("package_id", ""))
                with lock:
                    state["done"] += 1
                    # Up-to-date crates count towards the bar but aren't "compiling".
                    if name and not message.get("fresh"):
                        state["message"] = f"Compiling {name}"
            elif reason == "compiler-message":
                rendered = message.get("message", {}).get("rendered")
                if rendered:
                    out.write(rendered)
    stop.set()
    timer.join()
    done = state["done"]
    write(path, "building", done, done, "", build_id, bundle, units=done)


if __name__ == "__main__":
    command = sys.argv[1]
    if command == "write":
        write(*sys.argv[2:9])
    elif command == "cargo":
        cargo(*sys.argv[2:6])
    else:
        sys.exit(f"unknown command {command}")
