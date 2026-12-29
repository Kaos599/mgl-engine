"""Drive the compiled command using a real terminal and a temporary queue."""
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time
import unittest

BIN = os.environ.get("MGL_BIN")


@unittest.skipUnless(BIN and os.name == "posix", "Set MGL_BIN to a Unix mgl with tui")
class CliTests(unittest.TestCase):
    def test_rejects_noninteractive_and_json(self):
        for flags in ([], ["--json"]):
            result = subprocess.run([BIN, *flags, "tui"], stdin=subprocess.DEVNULL,
                                    capture_output=True, timeout=10)
            self.assertEqual(result.returncode, 2)
            if flags:
                self.assertEqual(json.loads(result.stdout)["error"], "invalid_input")

    def test_terminal_to_cli(self):
        import fcntl
        import pty
        import struct
        import termios

        with tempfile.TemporaryDirectory() as tmp:
            master, slave = pty.openpty()
            self.addCleanup(os.close, master)
            self.addCleanup(os.close, slave)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
            before = termios.tcgetattr(slave)
            env = {**os.environ, "TERM": "xterm-256color", "TMPDIR": tmp}
            cli = [BIN, "--state-dir", str(Path(tmp) / "state")]
            args = cli + ["tui", "--external-worker", "--downloads", str(Path(tmp) / "out")]
            with subprocess.Popen(args, stdin=slave, stdout=slave, stderr=slave, env=env) as child:
                def expect(text):
                    deadline = time.monotonic() + 12
                    output = b""
                    while text.encode() not in output:
                        if time.monotonic() > deadline or child.poll() is not None:
                            self.fail(f"Did not see {text!r}. Last bytes {output[-300:]!r}")
                        if select.select([master], [], [], 0.1)[0]:
                            output += os.read(master, 65536)

                try:
                    expect("Search or browse")
                    self.assertFalse(list(Path(tmp).glob("mgl-tui-*")))
                    os.write(master, b"?")
                    expect("Keyboard guide")
                    os.write(master, b"?")
                    expect("Search or browse")
                    # An external worker is required to run this synthetic job.
                    os.write(master, b"\x1b[200~" + b"ab" * 20 + b"\x1b[201~\r")
                    expect("Download folder")
                    os.write(master, b"\x15fixture\r")
                    expect("Added job")
                    os.write(master, b"q")
                    # On Darwin, restoring termios may wait until the terminal
                    # has consumed the last curses output. Keep reading the PTY
                    # like a terminal emulator until the client has exited.
                    deadline = time.monotonic() + 12
                    while child.poll() is None:
                        if time.monotonic() > deadline:
                            self.fail("TUI did not exit after Q")
                        if select.select([master], [], [], 0.1)[0]:
                            os.read(master, 65536)
                    self.assertEqual(child.returncode, 0)
                finally:
                    if child.poll() is None:
                        child.kill()
            self.assertEqual(before, termios.tcgetattr(slave))
            job, = json.loads(subprocess.check_output(cli + ["--json", "list"], timeout=10))
            self.assertEqual((job["state"], job["protocol"]), ("queued", "torrent"))
            self.assertEqual(Path(job["output"]).name, "fixture")
