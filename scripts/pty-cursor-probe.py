#!/usr/bin/env python3
"""Record the surface's output through a PTY and count cursor traffic.

Run this OUTSIDE the sandbox (it needs `openpty`, which the sandbox refuses):

    /usr/bin/python3 scripts/pty-cursor-probe.py

It starts a local OpenAI-compatible stub that answers slowly, launches `pearl`
in a PTY pointed at that stub, types one row, lets it run, and then counts how
many times the app asks the terminal to show the cursor (`ESC[?25h`), to place
it (`ESC[y;xH`), and to set its shape (`ESC[N q`) per second while the task is
running and the human sits in the input area.

The claim under test: with a task moving, the loop wakes every 33 ms (BUSY_TICK)
and on every frame ratatui calls `show_cursor` + `set_cursor_position` and the
loop re-issues `SetCursorStyle`. A terminal resets its blink timer on each of
those, so the caret flickers instead of holding still.
"""
import json
import os
import pty
import re
import select
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DELAY = float(os.environ.get("PROBE_DELAY", "6"))
HITS = []  # one entry per model request the stub answered
ANSWER = "working on it\n\n```plan\nrounds: 3\ntokens: 9k\nminutes: 1\n```"


class Stub(BaseHTTPRequestHandler):
    def do_POST(self):
        HITS.append(time.time())
        length = int(self.headers.get("content-length", 0))
        self.rfile.read(length)
        time.sleep(DELAY)
        body = (
            '{"id":"1","model":"deepseek-chat","choices":[{"index":0,'
            '"message":{"role":"assistant","content":%r},"finish_reason":"stop"}],'
            '"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}'
            % ANSWER
        ).replace("'", '"')
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body.encode())

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def log_message(self, *args):
        pass


SHOW = re.compile(rb"\x1b\[\?25h")
HIDE = re.compile(rb"\x1b\[\?25l")
MOVE = re.compile(rb"\x1b\[\d+;\d+H")
SHAPE = re.compile(rb"\x1b\[\d q")
STAMP = re.compile(rb"\x1b\[\?25h|\x1b\[\?25l|\x1b\[\d;\d+H|\x1b\[\d q")


def count(buf):
    return {
        "show": len(SHOW.findall(buf)),
        "hide": len(HIDE.findall(buf)),
        "move": len(MOVE.findall(buf)),
        "shape": len(SHAPE.findall(buf)),
    }


LOG = "probe-log.jsonl"

# The lines `pearl` asks to have in `.gitignore` before it opens the surface.
# A launch on a terminal runs that check and asks on stdin/stdout, so a repo
# without them would answer the probe's first keystroke with a yes/no prompt.
IGNORE = [
    ".pearl-*",
    "pearl-log.jsonl",
    "pearl-log.before-fresh.*.jsonl",
    "pearl-log.lock",
    "pearl-state.jsonl",
    "pearl-*.jsonl.idx",
    "pearl-*.jsonl.state",
    "pearl-round-failures.jsonl",
]


def prepare(root):
    """Make `root` a workspace `pearl` will start in, and seed a readable log.

    `pearl` insists `--root` is a repository's own top level (it runs tools in
    the tree and binds a line to its branch), so the probe's scratch directory
    has to be a git repository rather than a bare folder. The root is
    canonicalized because git reports the resolved path and a symlinked `/tmp`
    would otherwise compare unequal to what was asked for. The log is written
    with one launch record: the launch resumes a named log, and a file holding
    nothing is a typo it refuses (`no log at ...`).
    """
    root = os.path.realpath(root)
    os.makedirs(root, exist_ok=True)
    if not os.path.exists(os.path.join(root, ".git")):
        subprocess.run(
            ["git", "init", "-q", root],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    gitignore = os.path.join(root, ".gitignore")
    present = set()
    if os.path.exists(gitignore):
        with open(gitignore, encoding="utf-8") as f:
            present = {line.strip() for line in f}
    missing = [line for line in IGNORE if line not in present]
    if missing:
        with open(gitignore, "a", encoding="utf-8") as f:
            f.write("# Pearl runtime state and scratch output\n" + "\n".join(missing) + "\n")
    log = os.path.join(root, LOG)
    if not os.path.exists(log) or os.path.getsize(log) == 0:
        with open(log, "w", encoding="utf-8") as f:
            f.write(json.dumps({"seq": 0, "role": "launch", "content": ""}) + "\n")
    return root


def main():
    pearl = os.environ.get("PROBE_BIN", "target/debug/pearl")
    root = prepare(os.environ.get("PROBE_ROOT", ".probe-root"))
    server = ThreadingHTTPServer(("127.0.0.1", 0), Stub)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()

    env = dict(os.environ)
    env["PEARL_BASE_URL"] = "http://127.0.0.1:%d/v1" % port
    env["DEEPSEEK_API_KEY"] = "probe-key"
    env["TERM"] = env.get("TERM", "xterm-256color")
    env["PEARL_CONFIG"] = env.get("PROBE_CONFIG", os.path.join(root, ".probe-config"))

    # `--root` and `--log` are global and land either side of the subcommand;
    # `--fresh` is not, so it goes before `queue` or clap refuses it. The seed
    # log is resumed on purpose: a fresh mark is what the launch writes today,
    # and the probe measures the surface, not that door.
    args = [pearl, "queue", "--root", root, "--log", LOG]
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(root)
        os.execvpe(pearl, args, env)

    def drain(seconds):
        out = b""
        deadline = time.time() + seconds
        while time.time() < deadline:
            r, _, _ = select.select([fd], [], [], 0.05)
            if not r:
                continue
            try:
                chunk = os.read(fd, 65536)
            except OSError:
                break
            if not chunk:
                break
            out += chunk
        return out

    def send(text):
        os.write(fd, text.encode())

    drain(1.5)  # the first frame
    idle = count(drain(1.0))  # nothing moving yet

    # `a` opens the draft; letters typed before one is open are commands, not
    # words, and the row would never exist. A row placed this way is unheld and
    # starts on its own -- `␠` would pause it, so the probe never presses it.
    send("a")
    drain(0.3)
    send("probe row")
    drain(0.3)
    send("\r")  # hand the row in; the draft closes
    drain(0.8)
    # ...and open it again, because the caret is only in the input area while a
    # draft is open, and that is the state the report is about.
    send("a")
    drain(0.4)

    running = count(drain(3.0))  # a task is moving, the caret sits in the prompt

    send("\x03")  # leave
    time.sleep(0.3)
    send("q")
    drain(0.5)
    try:
        os.close(fd)
    except OSError:
        pass
    try:
        os.waitpid(pid, 0)
    except ChildProcessError:
        pass

    print("idle   (1 s):", idle)
    print("moving (3 s):", running)
    print()
    per_second = {k: round(v / 3.0, 1) for k, v in running.items()}
    print("while moving, per second:", per_second)
    print()
    # A run where the stub was never called measured a screen at rest, so the
    # cursor counts say nothing about a moving task. Say so instead of calling
    # that "no per-frame cursor traffic".
    print("model requests answered:", len(HITS))
    if not HITS:
        print("verdict: INCONCLUSIVE -- no task reached the model, nothing was moving")
        return 1
    print(
        "verdict:",
        "REDRAW STORM CONFIRMED"
        if per_second["show"] > 5
        else "no per-frame cursor traffic",
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
