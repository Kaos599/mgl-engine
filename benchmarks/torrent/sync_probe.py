"""Linux timing probe for the two resume-file synchronization calls."""
import json
import os
from pathlib import Path
import statistics
import tempfile
import time


def once():
    with tempfile.TemporaryDirectory() as root:
        path = Path(root) / ".mgl.resume"
        with tempfile.NamedTemporaryFile(dir=root) as file:
            file.write(bytes(2048))
            file.flush()
            start = time.perf_counter_ns()
            os.fsync(file.fileno())
            file_us = (time.perf_counter_ns() - start) / 1e3
            os.link(file.name, path)
        fd = os.open(root, os.O_DIRECTORY)
        try:
            start = time.perf_counter_ns()
            os.fsync(fd)
            dir_us = (time.perf_counter_ns() - start) / 1e3
        finally:
            os.close(fd)
        return dict(file_us=file_us, dir_us=dir_us, total_us=file_us + dir_us)


if __name__ == "__main__":
    samples = [once() for _ in range(15)]
    print(json.dumps(dict(samples=samples,
                          medians={k: statistics.median(s[k] for s in samples)
                                   for k in samples[0]}), indent=2))
