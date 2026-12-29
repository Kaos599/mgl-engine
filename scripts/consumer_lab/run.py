"""Compile isolated Linux clients as fresh Git consumers of the supplied checkout."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from origin import exercise

HERE = Path(__file__).resolve().parent
CLIENTS = {
    "direct": ("mgl-http", "", 'tokio-util = "0.7"'),
    "queue": ("mgl-engine", "http", ""),
    "torrent": ("mgl-engine", "torrent", 'tempfile = "3"\nanyhow = "1"'),
}


def check_tree(client, rows, rev):
    names = {row.split()[0] for row in rows}
    expected = {"mgl-policy", "mgl-torrent" if client == "torrent" else "mgl-http"}
    if client != "direct":
        expected.add("mgl-engine")
    modules = {n for n in names if n.startswith("mgl-")}
    assert modules == expected, modules
    sqlite = {"rusqlite", "libsqlite3-sys"}
    assert names & sqlite == (set() if client == "direct" else sqlite)
    assert not names & {"aes", "cbc", "roxmltree", "uniffi", "ndk", "tauri", "expo"}
    assert not any(n.startswith("jni") for n in names)
    assert any(n.startswith("librqbit") for n in names) == (client == "torrent")
    for row in rows:
        if row.split()[0] in expected:
            assert f"?rev={rev}#" in row, row
    print(client, sorted(modules), flush=True)


def test(client, repo, rev, folder, env):
    package, feature, extra = CLIENTS[client]
    features = f'"{feature}"' if feature else ""
    (folder / "src").mkdir(parents=True)
    shutil.copyfile(HERE / f"{client}.rs", folder / "src/main.rs")
    (folder / "Cargo.toml").write_text(f'''[workspace]
[package]
name = "isolated-{client}"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
{package} = {{ git = "{repo.as_uri()}", rev = "{rev}", default-features = false, features = [{features}] }}
tokio = {{ version = "1", features = ["rt-multi-thread", "macros", "time"] }}
{extra}
[profile.dev]
debug = 0
''')
    subprocess.run(["cargo", "build", "-j2"], cwd=folder, env=env, check=True)
    rows = subprocess.check_output(
        ["cargo", "tree", "--locked", "-e", "normal,build", "--prefix", "none"],
        cwd=folder, env=env, text=True,
    )
    check_tree(client, rows.splitlines(), rev)
    exe = Path(env["CARGO_TARGET_DIR"]) / "debug" / f"isolated-{client}"
    if client == "torrent":
        subprocess.run([exe], cwd=folder, env=env, timeout=120, check=True)
    else:
        exercise(exe)


if __name__ == "__main__":
    if not __debug__ or not sys.platform.startswith("linux"):
        raise SystemExit("Use Linux and enable Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--rev", default="HEAD")
    args = parser.parse_args()
    repo = args.checkout.resolve()
    revision = subprocess.check_output(
        ["git", "-C", repo, "rev-parse", "--verify", "--end-of-options", args.rev + "^{commit}"],
        text=True,
    ).strip()
    print("Testing", revision, flush=True)
    with tempfile.TemporaryDirectory() as scratch:
        target = Path(os.environ.get("CARGO_TARGET_DIR", Path(scratch) / "target")).resolve()
        environment = {**os.environ, "CARGO_TARGET_DIR": str(target)}
        for key in CLIENTS:
            test(key, repo, revision, Path(scratch) / key, environment)
