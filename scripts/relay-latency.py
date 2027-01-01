"""Run the isolated core latency probe idle and with three CPU workers per core.

From the repository root, build the test binary and pass the executable path
Cargo prints to this script. Run on a machine that can spare a burst of load.

    nice -n 15 cargo test --manifest-path src-tauri/Cargo.toml -j4 -p chord-core --lib --no-run
    python3 scripts/relay-latency.py PATH_TO_CORE_TEST_BINARY

Both ends and the broker share the host. Open includes hello. History uses a
generated 240-message transcript. The other timings sample the hub lock,
thread startup, a file read and local history dispatch outside the round trip.
One warmup is discarded.
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def worker(folder, index, deadline):
    path = Path(folder) / str(index)
    path.touch(exist_ok=False)
    while time.monotonic() < deadline:
        if index == 0:
            with path.open("wb") as file:
                file.write(bytes(256 * 1024))
                file.flush()
                os.fsync(file.fileno())
            path.read_bytes()
        else:
            sum(range(100000))


def measure(binary):
    probe = [binary, "measure_relay_latency", "--include-ignored", "--nocapture"]
    print("idle", flush=True)
    subprocess.run(probe, check=True)
    count = 3 * (os.cpu_count() or 1)
    print(f"loaded ({count} CPU workers and one disk worker)", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        workers = []
        deadline = time.monotonic() + 40
        try:
            for index in range(count + 1):
                command = [
                    sys.executable, __file__, "--worker", folder, str(index), str(deadline)
                ]
                workers.append(subprocess.Popen(command))
            while len(os.listdir(folder)) < len(workers):
                if any(p.poll() is not None for p in workers):
                    raise RuntimeError("load worker exited during startup")
                time.sleep(0.01)
            subprocess.run(probe, check=True, timeout=deadline - time.monotonic())
            if any(p.poll() is not None for p in workers):
                raise RuntimeError("load ended before the probe finished")
        finally:
            for process in workers:
                process.kill()
            for process in workers:
                process.wait()


if __name__ == "__main__":
    if len(sys.argv) == 5 and sys.argv[1] == "--worker":
        worker(sys.argv[2], int(sys.argv[3]), float(sys.argv[4]))
    elif len(sys.argv) == 2:
        measure(sys.argv[1])
    else:
        sys.exit("Usage: python3 scripts/relay-latency.py PATH_TO_CORE_TEST_BINARY")
