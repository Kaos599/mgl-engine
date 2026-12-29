"""Exercise the standalone CLI against libtorrent-rasterbar on loopback only.

Use Python 3.12 with the optional libtorrent==2.0.16 Python wheel.
The two seeds and final receiver use separate sessions and storage.
"""
import argparse
import hashlib
import json
from pathlib import Path
import random
import socket
import subprocess
import tempfile
import time

import libtorrent as lt


def session():
    return lt.session(dict(
        listen_interfaces="127.0.0.1:0", outgoing_interfaces="127.0.0.1",
        enable_dht=False, dht_bootstrap_nodes="", enable_lsd=False,
        enable_upnp=False, enable_natpmp=False,
        enable_outgoing_utp=False, enable_incoming_utp=False,
        allow_multiple_connections_per_ip=True,
    ))


def wait_for(label, predicate, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(0.05)
    raise TimeoutError(label)


def run(binary, root):
    data = random.Random(7).randbytes(8 * 1024 * 1024 + 113)
    name = "fixture.bin"
    first = root / "first"
    backup = root / "backup"
    last = root / "last"
    for directory in (first, backup, last):
        directory.mkdir()
    for directory in (first, backup):
        (directory / name).write_bytes(data)
    files = lt.file_storage()
    lt.add_files(files, str(first / name))
    torrent = lt.create_torrent(files, 128 * 1024, lt.create_torrent.v1_only)
    lt.set_piece_hashes(torrent, str(first))
    info = lt.torrent_info(torrent.generate())
    magnet = "magnet:?xt=urn:btih:" + str(info.info_hashes().v1)
    original, replacement = session(), session()
    seed = original.add_torrent(dict(ti=info, save_path=str(first)))
    wait_for("first seed", lambda: seed.status().is_seeding)
    for node in [original, replacement]:
        wait_for("listener", node.listen_port)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    cmd = [str(binary), "--json", "--state-dir", str(root / "queue")]

    def call(*args):
        p = subprocess.run(cmd + list(map(str, args)), cwd=root, capture_output=True, timeout=30)
        if p.returncode:
            raise RuntimeError(args, p.stdout, p.stderr)
        return json.loads(p.stdout)

    job = call("add", magnet, "-o", "received", "--no-dht", "--no-trackers",
               "--no-web-seeds", "--listen", f"127.0.0.1:{port}",
               "--peer", f"127.0.0.1:{original.listen_port()}",
               "--peer", f"127.0.0.1:{replacement.listen_port()}",
               "--limit", 2097152, "--seed", "--seed-ratio-limit", 1, "--enqueue")["id"]

    def checkpoint():
        if worker.poll() is not None:
            raise RuntimeError(worker.communicate(), call("status", job))
        row = call("status", job)
        if row["downloaded"] >= 1048576:
            return row["downloaded"]

    def start():
        return subprocess.Popen(cmd + ["run"], cwd=root, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE)

    worker = start()
    try:
        progress = wait_for("partial download", checkpoint)
        assert progress < len(data), progress
    finally:
        worker.kill()
        worker.wait()
    original.remove_torrent(seed)
    wait_for("remove first seed", lambda: not original.get_torrents())
    assert (root / "received/.mgl.resume").is_file()
    # Check the actual file rather than assuming progress has reached disk.
    output = root / "received" / name
    partial = output.read_bytes()
    size = info.piece_length()
    intact = [i for i in range(0, len(data), size)
              if partial[i:i+size] == data[i:i+size]]
    saved = sum(len(data[i:i+size]) for i in intact)
    assert 1048576 <= saved < len(data), saved
    damaged = intact[0]
    with output.open("r+b") as fd:
        fd.seek(damaged)
        fd.write(bytes([data[damaged] ^ 1]))
    assert output.read_bytes()[damaged] != data[damaged]
    required = len(data) - saved + size
    second = replacement.add_torrent(dict(ti=info, save_path=str(backup)))
    wait_for("backup seed", lambda: second.status().is_seeding)
    worker = start()
    try:
        wait_for("download from replacement", lambda: checkpoint() == len(data))
        assert (root / "received" / name).read_bytes() == data
        wait_for("payload counter", lambda: second.status().total_payload_upload >= required)
        replacement.pause()
        wait_for("drain connections", lambda: second.status().num_peers == 0)
        sent = second.status().total_payload_upload
        assert required <= sent <= len(data) - 524288, (required, sent)
        replacement.remove_torrent(second)
        wait_for("remove backup seed", lambda: not replacement.get_torrents())
        sink = session()
        receiver = sink.add_torrent(dict(ti=info, save_path=str(last)))
        def ready():
            status = receiver.status()
            return status.state == lt.torrent_status.downloading and not status.paused

        wait_for("receiver file check", ready)
        receiver.connect_peer(("127.0.0.1", port))
        wait_for("download from MGL", lambda: receiver.status().is_seeding)
        assert (last / name).read_bytes() == data
        stdout, stderr = worker.communicate(timeout=20)
        assert worker.returncode == 0 and json.loads(stdout)["complete"] == 1, (stdout, stderr)
    finally:
        if worker.poll() is None:
            worker.kill()
            worker.wait()
    assert call("verify", job) == {"verified": job}
    final = call("status", job)
    assert final["state"] == "complete" and final["uploaded"] >= len(data), final
    return dict(libtorrent=lt.version, bytes=len(data), sha256=hashlib.sha256(data).hexdigest(),
                observed_before_kill=progress, intact_before_damage=saved,
                damaged_offset=damaged, piece_bytes=size, required_bytes=required,
                replacement_payload_bytes=sent,
                mgl_uploaded=final["uploaded"], verified=True, seed_ratio_limit=1)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(run(args.binary.resolve(), Path(tmp))))
