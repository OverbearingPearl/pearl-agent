#!/usr/bin/env python3
"""Measure interactive startup, steady RSS, open handles and bytes painted.

Launch a release `pearl` in a 140x32 PTY three ways and print the median of
each reading:

    cold    an empty git repository, no log or state
    warm    the same repository launched again
    reopen  the same repository with a copy of an existing log and state

`first_ms` is process start to the first byte the surface writes (the first
frame the person can act on), `frame_ms` adds the quiet window that lets the
frame finish, `rss_kb` is the process's resident set after it, and `handles`
counts the file descriptors `lsof` reports. A run that exits before the frame
is reported in the `exited` column.

Usage: scripts/startup-bench.py target/release/pearl [pearl-log.jsonl] [pearl-state.jsonl]
"""

import argparse
import fcntl
import os
import pty
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time

IGNORE = (
    ".pearl-*\n"
    "pearl-log.jsonl\n"
    "pearl-log.before-fresh.*.jsonl\n"
    "pearl-log.lock\n"
    "pearl-state.jsonl\n"
    "pearl-*.jsonl.idx\n"
    "pearl-*.jsonl.state\n"
    "pearl-round-failures.jsonl\n"
)


def init_repo(root):
    with open(os.path.join(root, ".gitignore"), "w", encoding="utf-8") as fh:
        fh.write(IGNORE)
    git = ["git", "-c", "user.email=bench@example.com", "-c", "user.name=bench"]
    subprocess.run(["git", "init", "-q"], cwd=root, check=True)
    subprocess.run(git + ["add", ".gitignore"], cwd=root, check=True)
    subprocess.run(git + ["commit", "--allow-empty", "-qm", "init"], cwd=root, check=True)


def launch(binary, root, config):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 140, 0, 0))
    env = dict(os.environ)
    env.update({
        "TERM": "xterm-256color",
        "PEARL_CONFIG": config,
        "PEARL_BASE_URL": "http://127.0.0.1:1/v1",
    })
    env.pop("DEEPSEEK_API_KEY", None)
    started = time.perf_counter()
    proc = subprocess.Popen(
        [binary], cwd=root, env=env, stdin=slave, stdout=slave, stderr=slave,
        start_new_session=True,
    )
    os.close(slave)
    painted = b""
    first = None
    quiet_until = None
    deadline = started + 10.0
    while time.perf_counter() < deadline:
        ready, _, _ = select.select([master], [], [], 0.02)
        if ready:
            try:
                chunk = os.read(master, 65536)
            except OSError:
                break
            if not chunk:
                break
            if first is None:
                first = time.perf_counter()
            painted += chunk
            quiet_until = time.perf_counter() + 0.08
        elif quiet_until and time.perf_counter() >= quiet_until and len(painted) > 500:
            break
        if proc.poll() is not None:
            break
    frame = time.perf_counter()
    rss = subprocess.run(
        ["ps", "-o", "rss=", "-p", str(proc.pid)], capture_output=True, text=True,
    ).stdout.strip()
    try:
        lsof = subprocess.run(
            ["lsof", "-p", str(proc.pid)], capture_output=True, text=True, timeout=5,
        ).stdout.splitlines()
        handles = len(lsof) - 1
    except (OSError, subprocess.TimeoutExpired):
        handles = -1
    if proc.poll() is None:
        os.write(master, b"q")
        end = time.perf_counter() + 2.0
        while time.perf_counter() < end and proc.poll() is None:
            time.sleep(0.02)
    if proc.poll() is None:
        proc.kill()
    try:
        proc.wait(timeout=2)
    except subprocess.TimeoutExpired:
        pass
    try:
        os.close(master)
    except OSError:
        pass
    return {
        "first_ms": (first - started) * 1000 if first else float("nan"),
        "frame_ms": (frame - started) * 1000,
        "rss_kb": int(rss) if rss else -1,
        "handles": handles,
        "bytes": len(painted),
        "exited": proc.returncode is not None,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("log", nargs="?")
    parser.add_argument("state", nargs="?")
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    binary = os.path.abspath(args.binary)
    src_log = os.path.abspath(args.log) if args.log else None
    src_state = os.path.abspath(args.state) if args.state else None
    base = tempfile.mkdtemp(prefix="pearl-startup-")
    try:
        config = os.path.join(base, "config.toml")
        def repo(name):
            root = os.path.join(base, name)
            os.makedirs(root)
            init_repo(root)
            return root
        cold = [launch(binary, repo(f"cold{i}"), config) for i in range(args.runs)]
        warm_root = repo("warm")
        warm = [launch(binary, warm_root, config) for _ in range(args.runs)]
        reopen_root = repo("reopen")
        if src_log:
            shutil.copy(src_log, os.path.join(reopen_root, "pearl-log.jsonl"))
        if src_state:
            shutil.copy(src_state, os.path.join(reopen_root, "pearl-state.jsonl"))
        reopen = [launch(binary, reopen_root, config) for _ in range(args.runs)]

        def summary(name, xs):
            med = lambda key: sorted(x[key] for x in xs)[len(xs) // 2]
            print(
                f"{name:8s} first_ms={med('first_ms'):7.1f} "
                f"frame_ms={med('frame_ms'):7.1f} rss_kb={med('rss_kb'):7d} "
                f"handles={med('handles'):4d} bytes={med('bytes'):6d} "
                f"exited={sum(x['exited'] for x in xs)}/{len(xs)}"
            )

        summary("cold", cold)
        summary("warm", warm)
        summary("reopen", reopen)
    finally:
        shutil.rmtree(base, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
