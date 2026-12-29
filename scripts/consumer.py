"""Build and run a fresh Cargo client outside the checkout without patches."""
import http.server
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading

root = Path(__file__).resolve().parents[1]
data = b"independent client\n" * 4096


class Source(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / "client"
    shutil.copytree(root / "examples/sdk", project, ignore=shutil.ignore_patterns("target", "Cargo.lock"))
    manifest = project / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace("../../crates/mgl-engine", (root / "crates/mgl-engine").as_posix()))
    env = {**os.environ, "CARGO_TARGET_DIR": str(root / "target")}
    subprocess.run(["cargo", "build"], cwd=project, env=env, check=True)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Source) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            subprocess.run(["cargo", "run", "--locked", "--", f"http://127.0.0.1:{server.server_port}/demo"],
                           cwd=project, env=env, check=True, timeout=60)
        finally:
            server.shutdown()
        assert (project / "payload.bin").read_bytes() == data
