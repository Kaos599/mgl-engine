"""Launch the optional terminal client from a checkout or via mgl tui."""
import argparse
import os
from pathlib import Path
import shutil
import signal
import sys

from engine import Engine


def binary_path(value):
    if value:
        return value
    root = Path(__file__).resolve().parents[1]
    for directory in ("bin", "target/release", "target/debug"):
        binary = root / directory / "mgl"
        if binary.is_file():
            return str(binary)
    return shutil.which("mgl")


def main():
    parser = argparse.ArgumentParser(description="Interactive MGL terminal")
    parser.add_argument("--bin", default=os.getenv("MGL_BIN"), help="path to the mgl executable")
    parser.add_argument("--state-dir", type=Path, default=os.getenv("MGL_STATE_DIR", ".mgl"))
    parser.add_argument("--downloads", type=Path, default=Path.home() / "Downloads" / "MGL")
    parser.add_argument("--external-worker", action="store_true",
                        help="manage the queue without launching a worker")
    args = parser.parse_args()
    binary = binary_path(args.bin)
    if not binary:
        parser.error("Build mgl-cli or pass --bin /path/to/mgl")
    if not sys.stdin.isatty() or not sys.stdout.isatty():
        parser.error("Use an interactive terminal. For scripts use mgl --json.")
    try:
        from terminal import run
    except ImportError:
        parser.error("This terminal client requires Python 3.10+ with curses.")

    def stop(signum, frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, stop)
    engine = Engine(binary, args.state_dir, args.downloads, external=args.external_worker)
    try:
        run(engine)
    finally:
        engine.close()


def launch():
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, RuntimeError) as error:
        sys.exit(f"MGL: {error}")


if __name__ == "__main__":
    launch()
