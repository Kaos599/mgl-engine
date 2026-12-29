"""Compare the Maglev v1.8 protocol library with MGL on seeded loopback payloads."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[3]
BASE = "de80a1dcf3865e2352f253a4783e006f95d6b5ea"


def build(folder, source, profile):
    engine = source == ROOT
    vendor = source / ("vendor" if engine else "native/maglev-core/vendor")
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
    lock = ROOT / "Cargo.lock" if engine else source / "native/maglev-core/Cargo.lock"
    shutil.copy(lock, folder / "Cargo.lock")
    subprocess.run(["cargo", "build", *([] if profile == "debug" else ["--release"])],
                   cwd=folder, check=True)
    return Path(os.environ["CARGO_TARGET_DIR"]) / profile / ("torrent-" + folder.name)


def run():
    args = argparse.ArgumentParser()
    args.add_argument("maglev", type=Path)
    args.add_argument("--profile", choices=["debug", "release"], default="release")
    args.add_argument("--mib", type=int, default=64)
    args.add_argument("--rounds", type=int, default=5)
    args = args.parse_args()
    maglev = args.maglev.resolve()
    commit = subprocess.check_output(["git", "-C", maglev, "rev-parse", "HEAD"], text=True).strip()
    if commit != BASE or subprocess.check_output(["git", "-C", maglev, "status", "--porcelain"]):
        raise SystemExit("Use a clean Maglev v1.8 checkout")
    if not (0 < args.mib <= 1024 and args.rounds > 0):
        raise SystemExit("Use 1–1024 MiB and at least one round")
    os.environ.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))
    samples = {"maglev": [], "mgl": []}
    with tempfile.TemporaryDirectory() as folder:
        binaries = {name: build(Path(folder) / name, source, args.profile)
                    for name, source in [("maglev", maglev), ("mgl", ROOT)]}
        for index in range(args.rounds):
            order = list(samples) if index % 2 == 0 else list(reversed(samples))
            for name in order:
                row = json.loads(subprocess.check_output([binaries[name], str(args.mib)], timeout=240))
                row["mib_s"] = args.mib * 1e6 / row["verified_us"]
                samples[name].append(row)
    medians = {name: {key: statistics.median(r[key] for r in rows)
                      for key in rows[0]} for name, rows in samples.items()}
    print(json.dumps(dict(profile=args.profile, mib=args.mib, maglev=commit,
                          samples=samples, medians=medians), indent=2))


if __name__ == "__main__":
    run()
