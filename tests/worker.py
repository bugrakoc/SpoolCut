#!/usr/bin/env python3
"""Linux process-boundary regressions using relocated CLI and worker binaries."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def wait_for(predicate):
    deadline = time.monotonic() + 15
    while not predicate():
        assert time.monotonic() < deadline, "process lifecycle timeout"
        time.sleep(0.03)


def stopped(pid):
    # Containers can leave a zombie waiting for init to collect it.
    try:
        return Path(f"/proc/{pid}/stat").read_text().split(") ")[1].startswith("Z")
    except FileNotFoundError:
        return True


def script(path, body):
    path.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
    path.chmod(0o755)


def check(root, binaries):
    app = root / "bin"
    app.mkdir()
    cli = app / "spoolcut"
    worker = app / "spoolcut-export"
    shutil.copy2(binaries / cli.name, cli)
    project = root / "test.json"
    project.write_text(json.dumps({
        "sources": {"a": str(Path(__file__).resolve().parent / "media/export-a.mp4")},
        "clips": [{"source": "a", "in_pts": 0, "out_pts": 24000}],
    }))
    dest = root / "result.mp4"
    args = [cli, "export", project, dest, "--video-only"]
    env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}")
    script(root / worker.name, "touch wrong-worker")

    def rejected(reason):
        result = subprocess.run(args, env=env, cwd=root, capture_output=True, timeout=20)
        assert result.returncode == 1 and reason in result.stderr, result
        assert not dest.exists() and not list(root.glob(".spoolcut-*"))

    rejected(b"Cannot start")
    assert not (root / "wrong-worker").exists()
    # The peer must receive no project data before protocol negotiation.
    script(worker, """echo '{"protocol":0,"version":"old","message":"ready"}'
if read -r job; then touch leaked; fi""")
    rejected(b"Incompatible")
    assert not (root / "leaked").exists()
    # A completion line alone must never authorize publication. Simulate
    # a crash after verification, trailing protocol noise and a name race.
    real = binaries / worker.name
    hello = subprocess.run([real], input=b"", capture_output=True, timeout=10).stdout.splitlines()[0]
    peer = """#!/usr/bin/env python3
import json, sys
from pathlib import Path
frame = %r
print(json.dumps(frame), flush=True)
job = json.loads(input())["message"]["start"]
(Path(job["stage"]) / "verified").write_bytes(b"staged")
frame["message"] = {"complete": {"report": "", "message": "", "promotion": None}}
print(json.dumps(frame), flush=True)
""" % json.loads(hello)
    for ending, reason in [
        ("sys.exit(7)", b"worker failed"),
        ("print('noise')", b"trailing"),
        ("Path(job['target']).write_bytes(b'other')", b"Publishing"),
    ]:
        worker.write_text(peer + ending + "\n")
        result = subprocess.run(args, env=env, cwd=root, capture_output=True, timeout=20)
        assert result.returncode == 1 and reason in result.stderr, result
        if reason == b"Publishing":
            assert dest.read_bytes() == b"other"
            dest.unlink()
        assert not dest.exists() and not list(root.glob(".spoolcut-*"))
    # Keep stdout open beyond a failed peer's lifetime. Waiting for EOF
    # before checking exit would leave this descendant alive for a minute.
    worker.write_text(peer.split('frame["message"]')[0] + """
import subprocess
print(json.dumps(dict(frame, message={"progress": 5})), flush=True)
child = subprocess.Popen(["sleep", "60"])
Path("holder").write_text(str(child.pid))
sys.exit(7)
""")
    result = subprocess.run(args, env=env, cwd=root, capture_output=True, timeout=5)
    assert result.returncode == 1 and stopped(int((root / "holder").read_text())), result
    assert not dest.exists() and not list(root.glob(".spoolcut-*"))
    shutil.copy2(real, worker)
    env["SPOOLCUT_EGUI_FFPROBE"] = str(root / "absent-probe")
    rejected(b"absent-probe")
    # Block in an actual tool invocation. This gives us a deterministic
    # observation point for killing either side or interrupting the CLI.
    probe = root / "probe"
    script(probe, 'echo "$PPID $$" > pids.tmp; mv pids.tmp pids; exec sleep 60')
    env["SPOOLCUT_EGUI_FFPROBE"] = str(probe)
    for scenario in ("interrupt", "worker", "parent"):
        pids = root / "pids"
        with subprocess.Popen(args, env=env, cwd=root, stderr=subprocess.PIPE) as parent:
            try:
                wait_for(pids.exists)
                child, tool = map(int, pids.read_text().split())
                assert os.getpgid(tool) == child
                if scenario == "interrupt":
                    parent.send_signal(signal.SIGINT)
                elif scenario == "worker":
                    os.kill(child, signal.SIGKILL)
                else:
                    parent.kill()
                _, err = parent.communicate(timeout=12)
                assert parent.returncode == {"interrupt": 130, "worker": 1, "parent": -9}[scenario], err
                wait_for(lambda: stopped(child) and stopped(tool))
                assert not dest.exists()
                if scenario != "parent":
                    assert not list(root.glob(".spoolcut-*"))
            finally:
                if parent.poll() is None:
                    parent.kill()
                pids.unlink(missing_ok=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory), Path(sys.argv[1]).resolve())
    print("Worker lookup, handshake, publication races, missing tool, cancellation and process death passed")
