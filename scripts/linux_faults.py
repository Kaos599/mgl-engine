"""Exercise actual file write refusal and a route change on an ephemeral Linux runner."""
import contextlib
import errno
import http.server
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time

from reliability import BODY, DIGEST, Origin


class RecordingOrigin(Origin):
    def do_GET(self):
        self.server.peers.add(self.client_address[0])
        super().do_GET()


def admin(*cmd):
    subprocess.run(["sudo", "-n", *cmd], check=True, timeout=20)


@contextlib.contextmanager
def routes(name):
    # Only the new namespace gets a route change. No default route or forwarding.
    admin("ip", "netns", "add", name)
    try:
        def inside(*args):
            admin("ip", "-n", name, *args)

        inside("link", "set", "lo", "up")
        for i in (1, 2):
            host = f"{name}h{i}"
            admin("ip", "link", "add", host, "type", "veth", "peer", "name", f"mgl{i}", "netns", name)
            admin("ip", "addr", "add", f"198.18.{i}.1/30", "dev", host)
            admin("ip", "link", "set", host, "up")
            inside("addr", "add", f"198.18.{i}.2/30", "dev", f"mgl{i}")
            inside("link", "set", f"mgl{i}", "up")
        # The server address belongs to the first host-side interface.
        # Keep it up and move the receiver's route to the second veth.
        def switch():
            inside("route", "replace", "198.18.1.1/32", "via", "198.18.2.1", "dev", "mgl2")
        yield switch
    finally:
        admin("ip", "netns", "del", name)


@contextlib.contextmanager
def volume(path):
    path.mkdir()
    admin("mount", "-t", "tmpfs", "-o", f"size=256M,mode=700,uid={os.getuid()}", "tmpfs", path)
    try:
        yield
    finally:
        admin("umount", path)


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(15)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def exercise(binary, root, server, ns, switch, workers):
    prefix = [binary, "--json", "--state-dir", root / "state"]
    runner = ["sudo", "-n", "ip", "netns", "exec", ns, "runuser", "-u",
              subprocess.check_output(["id", "-un"], text=True).strip(), "--", *prefix, "run"]
    url = f"http://198.18.1.1:{server.server_port}/payload"

    def cli(*args):
        return json.loads(subprocess.check_output([*prefix, *map(str, args)], timeout=30))

    def start(path):
        server.delay = .04
        job = cli("download", url, "-o", path, "--sha256", DIGEST, "--segments", 1, "--enqueue")["id"]
        proc = subprocess.Popen(runner)
        workers.callback(stop, proc)
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            row = cli("status", job)
            if row["active"] and row["downloaded"] > 0:
                return job, proc
            assert proc.poll() is None, row
            time.sleep(.06)
        raise TimeoutError(row)

    def finish(path, job):
        server.delay = .001
        subprocess.run(runner, check=True, timeout=60)
        assert path.read_bytes() == BODY
        assert cli("verify", job) == {"verified": job}
        cli("remove", job)

    output = root / "volume" / "payload"
    job, proc = start(output)
    # Admission succeeded before another writer took the remaining blocks.
    with (output.parent / "pressure").open("wb", buffering=0) as pressure:
        while True:
            try:
                pressure.write(bytes(1024 * 1024))
            except OSError as e:
                if e.errno != errno.ENOSPC:
                    raise
                break
        assert shutil.disk_usage(output.parent).free == 0
        assert proc.wait(45) == 1
        failure = cli("status", job)
        print("Full volume", failure, flush=True)
        assert failure["state"] == "failed" and not output.exists()
        assert failure["error"] == "DISK_FULL"
    Path(pressure.name).unlink()
    # Restore more than the 500 MiB admission floor plus 200 MiB hysteresis.
    admin("mount", "-t", "tmpfs", "-o", "remount,size=768M", "tmpfs", output.parent)
    cli("resume", job, "--enqueue")
    finish(output, job)

    output = root / "changed"
    job, proc = start(output)
    cli("config", "--offline", "true")
    assert proc.wait(30) == 0
    assert cli("status", job)["state"] == "queued" and not output.exists()
    assert server.peers == {"198.18.1.2"}
    switch()
    cli("config", "--offline", "false")
    finish(output, job)
    assert server.peers == {"198.18.1.2", "198.18.2.2"}, server.peers
    print(json.dumps(dict(peers=sorted(server.peers), recovered_bytes=len(BODY),
                          error=failure["error"], sha256=DIGEST)))


if __name__ == "__main__":
    if not __debug__ or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted" or os.getuid() == 0:
        sys.exit("Run with assertions as the regular user on an ephemeral GitHub-hosted runner")
    name = f"mgl{os.getpid()}"
    with tempfile.TemporaryDirectory() as tmp, routes(name) as switch, volume(Path(tmp) / "volume"):
        with http.server.ThreadingHTTPServer(("198.18.1.1", 0), RecordingOrigin) as origin:
            origin.ranges = []
            origin.peers = set()
            threading.Thread(target=origin.serve_forever, daemon=True).start()
            try:
                with contextlib.ExitStack() as workers:
                    exercise(Path(sys.argv[1]).resolve(), Path(tmp), origin, name, switch, workers)
            finally:
                origin.shutdown()
