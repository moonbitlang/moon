import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

root = Path.cwd()
cargo = ["cargo", "test", "--locked", "--test", "mod"]
report = ["-Z", "unstable-options", "--report-time", "--format", "json"]

# Prepare lazy test helpers before either sample so their first Cargo build
# cannot be charged to whichever test happens to start first.
subprocess.run(["cargo", "build", "--locked", "--bin", "moon", "--bin", "moonrun",
                "--example", "fake-moon-cram"], check=True)
subprocess.run([*cargo, "--no-run"], check=True)


def measure(label, filters):
    result = subprocess.run([*cargo, "--", *report, *filters], stdout=subprocess.PIPE,
                            encoding="utf-8", errors="replace")
    events = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{ ")]
    for event in events:
        if event.get("event") == "failed":
            print(event, flush=True)
    result.check_returncode()
    suite = next(e for e in events if e["type"] == "suite" and e["event"] == "ok")
    times = {e["name"]: e["exec_time"] for e in events if e["type"] == "test" and e["event"] == "ok"}
    assert len(times) == suite["passed"] and len(times) > 0
    print(f"{label} SUITE {json.dumps(suite)}", flush=True)
    for name, sec in sorted(times.items(), key=lambda item: -item[1]):
        print(f"{label} {sec:.3f} {name}")
    return times


parallel = measure("PARALLEL", [])
top = sorted(parallel, key=parallel.get, reverse=True)[:12]
serial = measure("SERIAL", ["--test-threads", "1", "--exact", *top])
assert set(serial) == set(top)
with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
    print("| Test | Parallel (s) | Serial (s) |\n| --- | ---: | ---: |", file=summary)
    for name in top:
        print(f"| `{name}` | {parallel[name]:.2f} | {serial[name]:.2f} |", file=summary)

# Replay the four public CLI operations in the native-stub snapshot test in
# fresh copies of the same fixture. Keep the toolchain, cwd and flags identical.
moon = root / "target/debug/moon.exe"
env = {**os.environ, "MOON_TOOLCHAIN_ROOT": str(Path.home() / ".moon"),
       "MOONRUN_OVERRIDE": str(root / "target/debug/moonrun.exe"), "MOON_DEP_CACHE": "off"}
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / "native_stub.in"
    shutil.copytree(root / "crates/moon/tests/test_cases/native_stub.in", project)
    for case, expected in [("native_1.in", 1), ("native_3.in", 3)]:
        for cmd in [["test", "--target", "native", "--sort-input", "--no-parallelize"],
                    ["run", "main", "--target", "native"]]:
            t = time.perf_counter()
            res = subprocess.run([moon, *cmd], cwd=project/case, env=env, check=True,
                                 stdout=subprocess.PIPE, encoding="utf-8", errors="replace")
            elapsed = time.perf_counter() - t
            assert "Hello world from" in res.stdout
            if cmd[0] == "test":
                assert f"Total tests: {expected}, passed: {expected}" in res.stdout
            print(f"NATIVE_STUB {elapsed:.3f} {case} {' '.join(cmd)}", flush=True)
