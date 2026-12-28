#!/usr/bin/env python3
"""Record the surface's output through a PTY and check two claims at once.

Run this OUTSIDE the sandbox (it needs `openpty`, which the sandbox refuses):

    /usr/bin/python3 scripts/pty-cursor-probe.py

It builds a throwaway superproject with two submodules (`vendored/tks` named
`tokenizer`, `deps/parser` named `parser`) unless `PROBE_ROOT` names one, starts
a local OpenAI-compatible stub that answers slowly, launches `pearl` in a PTY,
types one row naming both submodules, and then does not touch a key while the
task runs.

Two claims are measured:

1. `Continue after` appears on the superproject line by itself. The stub answers
   each submodule row with a plain completion and answers the coordinator's
   continuation with a `next` block that names both submodules again, so the
   default line owes a second round. The screen is read back for the words
   `Continue after` with no key pressed after the row was handed in.
2. Cursor traffic: how many times the app asks the terminal to show the cursor
   (`ESC[?25h`), to place it (`ESC[y;xH`), and to set its shape (`ESC[N q`) per
   second while the task is moving.
"""
import json
import os
import pty
import re
import select
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DELAY = float(os.environ.get("PROBE_DELAY", "6"))
QUIET = float(os.environ.get("PROBE_QUIET", "40"))
# One entry per model request the stub answered: whether it was a continuation.
HITS = []
ROW = "sync tokenizer with parser"
ANSWER = "working on it\n\n```plan\nrounds: 3\ntokens: 9k\nminutes: 1\n```"
CONTINUATION = (
    "round one finished\n```next\n"
    "left: tokenizer and parser still disagree\n"
    "fix: sync tokenizer with parser again\n```"
)


class Stub(BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("content-length", 0))
        raw = self.rfile.read(length)
        text = raw.decode("utf-8", "replace")
        continuation = "dispatched rows settled" in text
        HITS.append({"at": time.time(), "continuation": continuation})
        time.sleep(DELAY)
        if continuation and sum(1 for h in HITS if h["continuation"]) == 1:
            answer = CONTINUATION
        else:
            answer = ANSWER
        body = json.dumps(
            {
                "id": "1",
                "model": "deepseek-chat",
                "choices": [
                    {
                        "index": 0,
                        "message": {"role": "assistant", "content": answer},
                        "finish_reason": "stop",
                    }
                ],
                "usage": {
                    "prompt_tokens": 10,
                    "completion_tokens": 5,
                    "total_tokens": 15,
                },
            }
        )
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
ESCAPE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
CONTINUE = re.compile(rb"Continue after")


def count(buf):
    return {
        "show": len(SHOW.findall(buf)),
        "hide": len(HIDE.findall(buf)),
        "move": len(MOVE.findall(buf)),
        "shape": len(SHAPE.findall(buf)),
    }


def plain(buf):
    """Strip terminal escapes so words a frame split apart read whole."""
    return ESCAPE.sub(b" ", buf)


def git(dir, args):
    env = dict(os.environ)
    env["GIT_AUTHOR_NAME"] = "probe"
    env["GIT_AUTHOR_EMAIL"] = "probe@example.com"
    env["GIT_COMMITTER_NAME"] = "probe"
    env["GIT_COMMITTER_EMAIL"] = "probe@example.com"
    subprocess.run(
        ["git", "-c", "protocol.file.allow=always", "-C", dir] + args,
        env=env,
        check=True,
        capture_output=True,
    )


def make_superproject():
    """A superproject with two real gitlink submodules, as the stories build."""
    base = tempfile.mkdtemp(prefix="pearl-probe-")
    root = os.path.join(base, "super")
    os.makedirs(root)
    git(root, ["init", "-q", "-b", "main"])
    with open(os.path.join(root, "base.txt"), "w") as f:
        f.write("base")
    git(root, ["add", "base.txt"])
    git(root, ["commit", "-qm", "base"])
    for name, relpath in (("tokenizer", "vendored/tks"), ("parser", "deps/parser")):
        source = os.path.join(base, name + "-source")
        os.makedirs(source)
        git(source, ["init", "-q", "-b", "main"])
        with open(os.path.join(source, "inner.txt"), "w") as f:
            f.write("inner")
        git(source, ["add", "inner.txt"])
        git(source, ["commit", "-qm", "inner"])
        git(root, ["submodule", "add", "-q", source, relpath])
    modules = (
        '[submodule "tokenizer"]\n\tpath = vendored/tks\n\turl = ../tokenizer\n'
        '[submodule "parser"]\n\tpath = deps/parser\n\turl = ../parser\n'
    )
    with open(os.path.join(root, ".gitmodules"), "w") as f:
        f.write(modules)
    git(root, ["add", ".gitmodules"])
    git(root, ["commit", "-qm", "add submodules"])
    return root


def main():
    pearl = os.path.abspath(os.environ.get("PROBE_BIN", "target/debug/pearl"))
    root = os.environ.get("PROBE_ROOT")
    if not root:
        root = make_superproject()
        print("superproject:", root)
    server = ThreadingHTTPServer(("127.0.0.1", 0), Stub)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()

    env = dict(os.environ)
    env["PEARL_BASE_URL"] = "http://127.0.0.1:%d/v1" % port
    env["PEARL_API_KEY"] = "probe-key"
    env["DEEPSEEK_API_KEY"] = "probe-key"
    env["TERM"] = env.get("TERM", "xterm-256color")
    env["PEARL_CONFIG"] = env.get("PROBE_CONFIG", os.path.join(root, ".probe-config"))

    # `--fresh` is a top-level flag with no `global = true`, so it must come
    # before the subcommand; after `queue` clap rejects it outright.
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(root)
        os.execvpe(
            pearl,
            [pearl, "--root", root, "--log", "probe-log.jsonl", "--fresh", "queue"],
            env,
        )

    def drain(seconds, watch=None):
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
            if watch is not None and watch[0] is None and CONTINUE.search(plain(out)):
                watch[0] = time.time()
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
    send(ROW)
    drain(0.3)
    handed = time.time()
    send("\r")  # hand the row in; the draft closes

    # Nothing is pressed from here until the quiet window ends: a key wakes the
    # surface's reader, and the claim is that the continuation arrives without
    # that wake. `settled` records when `Continue after` first reached the
    # screen, or stays None if it never did.
    settled = [None]
    quiet = drain(QUIET, watch=settled)
    moving = count(quiet)
    window = max(time.time() - handed, 1.0)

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
    print("moving (%.0f s):" % window, moving)
    print()
    per_second = {k: round(v / window, 1) for k, v in moving.items()}
    print("while moving, per second:", per_second)
    print()
    continuations = sum(1 for h in HITS if h["continuation"])
    print("model requests answered:", len(HITS), "continuations:", continuations)
    if not HITS:
        print("verdict: INCONCLUSIVE -- no task reached the model, nothing was moving")
        return 1
    if settled[0] is not None:
        print(
            "Continue after reached the screen %.1fs after the row was handed in, "
            "with no key pressed" % (settled[0] - handed)
        )
        cursor = "REDRAW STORM CONFIRMED" if per_second["show"] > 5 else "no per-frame cursor traffic"
        print("cursor verdict:", cursor)
        return 0
    print(
        "verdict: MISSING -- %d continuation(s) answered, but `Continue after` never "
        "reached the screen in %.0fs without a key press" % (continuations, QUIET)
    )
    return 2


if __name__ == "__main__":
    if shutil.which("git") is None:
        print("git is needed to build the probe superproject", file=sys.stderr)
        sys.exit(1)
    sys.exit(main())
