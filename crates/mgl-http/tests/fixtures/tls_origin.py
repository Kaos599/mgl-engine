"""A short-lived HTTPS origin and test CA in a private temporary directory."""
import http.server
import pathlib
import re
import ssl
import subprocess
import sys
import threading

BODY = bytes(range(256)) * 16


def openssl(*args):
    result = subprocess.run(["openssl", *args], timeout=10, capture_output=True)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors="replace"))


def configure():
    key = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes"]
    openssl("req", "-x509", *key, "-subj", "/CN=MGL fixture CA", "-days", "1",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-out", "ca.pem", "-keyout", "ca.key")
    openssl("req", "-new", *key, "-subj", "/CN=loopback",
            "-out", "server.csr", "-keyout", "server.key")
    pathlib.Path("extensions").write_text(
        "basicConstraints=critical,CA:FALSE\n"
        "extendedKeyUsage=serverAuth\n"
        "subjectAltName=IP:127.0.0.1\n"
    )
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", "1", "-days", "1", "-extfile", "extensions", "-out", "server.pem")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain("server.pem", "server.key")
    return context


class Origin(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        requested = self.headers.get("Range")
        if requested == "bytes=0-0":
            self.server.probed = True
        start, end = 0, len(BODY) - 1
        if requested:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", requested)
            if not match:
                self.send_error(416)
                return
            start, end = int(match[1]), int(match[2] or end)
            if not 0 <= start <= end < len(BODY):
                self.send_error(416)
                return
        self.send_response(206 if requested else 200)
        if requested:
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(BODY)}")
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("ETag", '"tls-v1"')
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end + 1 - start))
        self.end_headers()
        self.wfile.write(BODY[start:end + 1])


class Server(http.server.HTTPServer):
    def get_request(self):
        try:
            return super().get_request()
        except ssl.SSLError as error:
            self.alerts.append(error.reason)
            raise


with Server(("127.0.0.1", 0), Origin) as server:
    server.alerts = []
    server.probed = False
    server.socket = configure().wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print(server.server_port, flush=True)
    # Stop if the parent finishes or is interrupted.
    sys.stdin.buffer.read(1)
    server.shutdown()
    if not server.probed:
        raise RuntimeError("expected an HTTPS range probe")
    # A DNS, TCP or unrelated TLS failure is insufficient proof of rejection.
    expected = {"SSLV3_ALERT_BAD_CERTIFICATE", "TLSV1_ALERT_UNKNOWN_CA",
                "SSLV3_ALERT_CERTIFICATE_UNKNOWN"}
    if len(server.alerts) != 2 or any(reason not in expected for reason in server.alerts):
        raise RuntimeError(f"expected two certificate alerts, received {server.alerts}")
