"""Compare the Maglev v1.8 protocol library with MGL on seeded loopback payloads."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import sys
import hashlib

ROOT = Path(__file__).resolve().parents[3]
BASE = "de80a1dcf3865e2352f253a4783e006f95d6b5ea"


def build(folder, source, profile):
    engine = folder.name == "mgl"
    vendor = source / ("vendor" if source == ROOT else "native/maglev-core/vendor")
    folder.mkdir()
    path = ROOT / "crates/mgl-torrent" if engine else vendor / "librqbit"
    protocol = ('mgl-torrent = { path = "%s" }' if engine else
                'librqbit = { path = "%s", default-features = false, features = ["rust-tls"] }') % path.as_posix()
    features = '["engine"]' if engine else '[]'
    manifest = f"""
[workspace]
[package]
name = "torrent-{folder.name}"
version = "0.1.0"
edition = "2024"
[features]
default = {features}
engine = []
[dependencies]
{protocol}
anyhow = "1"
tempfile = "3"
tokio = {{version="1",features=["rt-multi-thread","macros","sync","time"]}}
reqwest = {{version="0.13",default-features=false,features=["rustls","socks","http2"]}}
[patch.crates-io]
rustls-platform-verifier = {{ path="{vendor.as_posix()}/rustls-platform-verifier" }}
librqbit-core = {{ path="{vendor.as_posix()}/librqbit-core" }}
[profile.dev]
debug = 0
[profile.release]
opt-level = "s"
lto = "thin"
strip = true
"""
    (folder / "Cargo.toml").write_text(manifest)
    (folder / "src").mkdir()
    shutil.copy(Path(__file__).with_name("transfer.rs"), folder / "src/main.rs")
    lock = ROOT / "Cargo.lock" if source == ROOT else source / "native/maglev-core/Cargo.lock"
    shutil.copy(lock, folder / "Cargo.lock")
    subprocess.run(["cargo", "build", *([] if profile == "debug" else ["--release"])],
                   cwd=folder, check=True)
    return Path(os.environ["CARGO_TARGET_DIR"]) / profile / ("torrent-" + folder.name)


def sample(binary, mib):
    cmd = [binary, str(mib)]
    if not sys.platform.startswith("linux"):
        return json.loads(subprocess.check_output(cmd, timeout=240))
    # Linux reports ru_maxrss in KiB. Include seed generation, receiver,
    # byte-for-byte validation and teardown in process resource statistics.
    with tempfile.TemporaryFile() as out, subprocess.Popen(cmd, stdout=out) as proc:
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        if proc.returncode:
            raise subprocess.CalledProcessError(proc.returncode, cmd)
        out.seek(0)
        row = json.load(out)
    row.update(cpu_seconds=round(usage.ru_utime + usage.ru_stime, 6),
               peak_rss_kib=usage.ru_maxrss, in_blocks=usage.ru_inblock,
               out_blocks=usage.ru_oublock)
    return row


def describe(path):
    return dict(bytes=path.stat().st_size, sha256=hashlib.sha256(path.read_bytes()).hexdigest())


def run():
    args = argparse.ArgumentParser()
    args.add_argument("maglev", type=Path)
    args.add_argument("--profile", choices=["debug", "release"], default="release")
    args.add_argument("--mib", type=int, default=64)
    args.add_argument("--rounds", type=int, default=5)
    args.add_argument("--reuse-build", action="store_true",
                      help="rerun previously built binaries from CARGO_TARGET_DIR")
    args = args.parse_args()
    maglev = args.maglev.resolve()
    commit = subprocess.check_output(["git", "-C", maglev, "rev-parse", "HEAD"], text=True).strip()
    if commit != BASE or subprocess.check_output(["git", "-C", maglev, "status", "--porcelain"]):
        raise SystemExit("Use a clean Maglev v1.8 checkout")
    if not (0 < args.mib <= 1024 and args.rounds > 0):
        raise SystemExit("Use 1–1024 MiB and at least one round")
    os.environ.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))
    sources = {"maglev": maglev, "fork": ROOT, "mgl": ROOT}
    samples = {name: [] for name in sources}
    with tempfile.TemporaryDirectory() as folder:
        if args.reuse_build:
            target = Path(os.environ["CARGO_TARGET_DIR"]) / args.profile
            binaries = {name: target / ("torrent-" + name) for name in samples}
        else:
            binaries = {name: build(Path(folder) / name, source, args.profile)
                        for name, source in sources.items()}
        for index in range(args.rounds):
            names = list(samples)
            position = index % len(names)
            order = names[position:] + names[:position]
            for name in order:
                row = sample(binaries[name], args.mib)
                row["mib_s"] = args.mib * 1e6 / row["verified_us"]
                samples[name].append(row)
    medians = {name: {key: statistics.median(r[key] for r in rows)
                      for key in rows[0]} for name, rows in samples.items()}
    print(json.dumps(dict(profile=args.profile, mib=args.mib, maglev=commit,
                          binaries={name: describe(path) for name, path in binaries.items()},
                          samples=samples, medians=medians), indent=2))


if __name__ == "__main__":
    run()
