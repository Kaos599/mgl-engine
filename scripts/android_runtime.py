"""Run the linked suites and a cross-process CLI download on a disposable AVD."""
import http.server
import json
from pathlib import Path
import re
import shlex
import subprocess
import threading
import time

from reliability import DIGEST, Origin


def adb(*args, expected=0):
    p = subprocess.run(["adb", *args], stdout=subprocess.PIPE, text=True, timeout=300)
    if p.returncode != expected:
        raise RuntimeError((args, p.returncode, p.stdout))
    return p.stdout.strip()


def exercise(directory, binaries, server):
    def command(*args):
        return ["adb", "shell", f"cd {directory} && export HOME=$PWD TMPDIR=$PWD && "
                f"umask 077 && exec {shlex.join(map(str, args))}"]

    def cli(*args, expected=0):
        return json.loads(adb(*command(*base, *args)[1:], expected=expected))

    for name, binary in binaries.items():
        adb("push", str(binary), f"{directory}/{name}")
        adb("shell", "chmod", "700", f"{directory}/{name}")
        if name != "mgl":
            subprocess.run(command(f"./{name}", "--test-threads=1"), check=True, timeout=300)

    base = ["./mgl", "--json", "--state-dir", f"{directory}/state"]
    device_port = int(adb("reverse", "tcp:0", f"tcp:{server.server_port}"))
    try:
        path = f"{directory}/payload"
        row = cli("download", f"http://127.0.0.1:{device_port}/file", "-o", path,
                  "--sha256", DIGEST, "--segments", "2", "--enqueue")
        job = row["id"]
        with subprocess.Popen(command(*base, "run")) as worker:
            try:
                until = time.monotonic() + 60
                while time.monotonic() < until:
                    status = cli("status", job)
                    if status["active"] and status["downloaded"]:
                        break
                    assert worker.poll() is None, status
                    time.sleep(0.2)
                else:
                    raise TimeoutError("no HTTP progress")
                assert cli("run", expected=4)["error"] == "busy"
                cli("pause", job)
                assert worker.wait(30) == 0
            finally:
                if worker.poll() is None:
                    worker.kill()
        assert cli("status", job)["state"] == "paused"
        server.delay = 0
        cli("resume", job, "--enqueue")
        assert cli("run")["complete"] == 1
        assert cli("verify", job) == {"verified": job}
        assert adb("shell", "sha256sum", path).split()[0] == DIGEST
        print("CLI verified transfer after pause and worker restart", DIGEST, flush=True)
    finally:
        adb("reverse", "--remove", f"tcp:{device_port}")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Android lab requires Python assertions")
    dest = Path("target/x86_64-linux-android/debug")
    artifacts = [json.loads(line) for line in (dest / "tests.jsonl").read_text().splitlines()]
    binaries = {a["target"]["name"]: a["executable"] for a in artifacts
                if a.get("executable") and "test" in a["target"]["kind"]}
    assert set(binaries) == {"standalone", "queue", "loopback"}, binaries
    binaries["mgl"] = dest / "mgl"
    assert adb("shell", "getprop", "ro.kernel.qemu") == "1"
    root = adb("shell", "mktemp", "-d", "/data/local/tmp/mgl.XXXXXXXX")
    if not re.fullmatch(r"/data/local/tmp/mgl\.[A-Za-z0-9]{8}", root):
        raise ValueError(root)
    def identity():
        if adb("shell", "realpath", root) != root:
            raise ValueError("unexpected emulator path")
        adb("shell", "test", "-d", root)
        fields = adb("shell", "stat", "-c", "%u:%a:%d:%i", root).split(":")
        if len(fields) != 4 or fields[:2] != [adb("shell", "id", "-u"), "700"]:
            raise ValueError("expected private shell-owned directory")
        return fields[2:]

    original = identity()
    try:
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as origin:
            origin.ranges = []
            origin.delay = 0.1
            threading.Thread(target=origin.serve_forever, daemon=True).start()
            try:
                exercise(root, binaries, origin)
            finally:
                origin.shutdown()
    finally:
        if identity() == original:
            adb("shell", "rm", "-rf", root)
