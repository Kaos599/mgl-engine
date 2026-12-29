"""Exercise the CLI, a fixed-response HTTP proxy and a local TLS rejection."""
import argparse
import base64
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import random
import re
import ssl
import subprocess
import tempfile
import threading
import urllib.parse

BODY = random.Random(42).randbytes(9 * 1024 * 1024 + 119)
DIGEST = hashlib.sha256(BODY).hexdigest()
PROXY_AUTH = "Basic " + base64.b64encode(b"fixture:proxy_marker").decode()
HEADERS = {
    "Authorization": "Bearer origin_marker",
    "Cookie": "fixture=cookie_marker",
    "X-Download": "test:header_marker",
}


class Endpoint(http.server.BaseHTTPRequestHandler):
    """No forwarding or host resolution. Both listeners answer from memory."""

    def log_message(self, *_):
        pass

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        self.server.seen.append((url, self.headers))
        if url.path in ("/same", "/cross"):
            self.send_response(302)
            self.send_header("Location", "/asset" if url.path == "/same" else self.server.other)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if url.path != "/asset":
            self.send_error(404)
            return
        requested = self.headers.get("Range")
        lo, hi = 0, len(BODY) - 1
        if requested:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", requested)
            if not match:
                self.send_error(416)
                return
            lo, hi = int(match[1]), int(match[2] or hi)
            if not 0 <= lo <= hi < len(BODY):
                self.send_error(416)
                return
        self.send_response(206 if requested else 200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("ETag", '"fixture"')
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(hi - lo + 1))
        if requested:
            self.send_header("Content-Range", f"bytes {lo}-{hi}/{len(BODY)}")
        self.end_headers()
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            self.wfile.write(memoryview(BODY)[lo:hi + 1])

    def do_CONNECT(self):
        # Terminate the simulated tunnel here. Never connect to the requested host.
        self.server.tunnels.append((self.path, self.headers))
        self.send_response_only(200, "Connection established")
        self.end_headers()
        self.connection.settimeout(10)
        try:
            with self.server.tls.wrap_socket(self.connection, server_side=True):
                self.server.handshakes.append("accepted")
        except ssl.SSLError as error:
            self.server.handshakes.append(error.reason)
        except OSError as error:
            self.server.handshakes.append(type(error).__name__)
        finally:
            self.server.done.set()


@contextlib.contextmanager
def listener():
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as server:
        server.seen, server.tunnels, server.handshakes = [], [], []
        server.done = threading.Event()
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


def untrusted_server(root):
    key, cert = root / "key.pem", root / "cert.pem"
    subprocess.run([
        "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
        "-keyout", key, "-out", cert, "-subj", "/CN=localhost",
        "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
    ], check=True, capture_output=True, timeout=30)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    return context


def exercise(binary, root, proxy, direct):
    # localhost and 127.0.0.1 always point at the same test machine. Maglev
    # exempts the latter literal from an explicitly configured user proxy.
    authority = f"localhost:{direct.server_port}"
    direct.other = proxy.other = f"http://127.0.0.1:{direct.server_port}/asset"
    proxy.tls = untrusted_server(root)
    proxy_url = f"http://fixture:proxy_marker@127.0.0.1:{proxy.server_port}"
    env = {k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy")}
    flags = [arg for k, v in HEADERS.items() for arg in ("-H", f"{k}: {v}")]

    def call(*args, expected=0):
        result = subprocess.run(
            [binary, "--json", "--state-dir", root / "state", *args],
            env=env, capture_output=True, timeout=60,
        )
        for marker in (b"_marker", PROXY_AUTH.split()[1].encode()):
            assert marker not in result.stdout + result.stderr, "request data in CLI output"
        assert result.returncode == expected, (args[0], result.returncode, result.stdout, result.stderr)
        return json.loads(result.stdout)

    def submit(url, name, *extra):
        return call("download", url + "?access=query_marker", "-o", root / name,
                    "--proxy", proxy_url, "--segments", "3", "--sha256", DIGEST, *flags, *extra)

    # Persist all request options, then load them in an independent worker.
    row = submit(f"http://{authority}/same", "same", "--enqueue")
    assert row["state"] == "queued" and not proxy.seen and not direct.seen
    call("run")
    assert call("status", str(row["id"]))["state"] == "complete"
    assert (root / "same").read_bytes() == BODY and not direct.seen
    assert {url.path for url, _ in proxy.seen} == {"/same", "/asset"}
    parts = [headers for url, headers in proxy.seen
             if url.path == "/asset" and headers.get("If-Range") == '"fixture"']
    assert any(h.get("Range") == "bytes=0-0" for _, h in proxy.seen)
    assert len(parts) >= 3, "expected three conditional range requests via the proxy"
    intervals = sorted(tuple(map(int, h["Range"].removeprefix("bytes=").split("-"))) for h in parts)
    assert intervals[0][0] == 0 and intervals[-1][1] == len(BODY) - 1
    assert all(a[1] + 1 == b[0] for a, b in zip(intervals, intervals[1:])), intervals
    redirected = submit(f"http://{authority}/cross", "cross")
    assert redirected["state"] == "complete"
    assert (root / "cross").read_bytes() == BODY and direct.seen
    assert any(url.path == "/cross" for url, _ in proxy.seen)
    for url, headers in proxy.seen:
        assert url.scheme == "http" and url.netloc == authority
        assert headers["Host"] == authority and headers["Proxy-Authorization"] == PROXY_AUTH
        for key, value in HEADERS.items():
            assert headers.get_all(key) == [value], key
    for url, headers in direct.seen:
        assert not url.netloc and url.path == "/asset" and not url.query
        assert all(key not in headers for key in (*HEADERS, "Proxy-Authorization"))

    # A CONNECT request is addressed to the proxy. The origin certificate
    # matches localhost but isn't trusted, so no origin request may be sent.
    before = len(proxy.seen), len(direct.seen)
    row = call("download", f"https://{authority}/asset", "-o", root / "tls",
               "--proxy", proxy_url, *flags, expected=1)
    assert row["state"] == "failed" and not (root / "tls").exists()
    assert proxy.done.wait(5) and len(proxy.handshakes) == len(proxy.tunnels) > 0
    for target, headers in proxy.tunnels:
        assert target == authority and headers["Proxy-Authorization"] == PROXY_AUTH
        assert all(key not in headers for key in HEADERS)
    assert all(reason in {"SSLV3_ALERT_CERTIFICATE_UNKNOWN", "TLSV1_ALERT_UNKNOWN_CA"}
               for reason in proxy.handshakes), proxy.handshakes
    # Caller-supplied proxy credentials cannot override the proxy URL.
    row = call("download", f"http://{authority}/asset", "-o", root / "invalid",
               "--proxy", proxy_url, "-H", "pRoXy-AuThOrIzAtIoN: invalid_marker", expected=1)
    assert row["error"] == "invalid_input" and not (root / "invalid").exists()
    assert before == (len(proxy.seen), len(direct.seen))
    call("list")
    print(json.dumps(dict(proxy_requests=len(proxy.seen), ranges=len(parts),
                          direct_requests=len(direct.seen), tls_alerts=proxy.handshakes,
                          sha256=DIGEST)))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run this test without Python optimization flags")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    opts = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp, listener() as proxy, listener() as direct:
        exercise(opts.binary.resolve(), Path(tmp), proxy, direct)
