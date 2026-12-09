#!/usr/bin/env python3
"""Ask a web server for the same page N times, one request after the
other, each on a new connection (HTTP/1.0), and report requests per
second and the latency of each request (median, spread).

    python3 load.py [URL] [N]     # default http://localhost:8080/ 200

Only Python's standard library. Every answer must be 200 with the same
body, or the run stops with an error."""
import http.client
import statistics
import sys
import time
from urllib.parse import urlsplit

url = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:8080/"
n = int(sys.argv[2]) if len(sys.argv) > 2 else 200
u = urlsplit(url)

def get():
    conn = http.client.HTTPConnection(u.hostname, u.port or 80, timeout=10)
    conn.request("GET", u.path or "/")
    r = conn.getresponse()
    body = r.read()
    conn.close()
    return r.status, body

first = get()  # one request first, outside the timing
times = []
start = time.perf_counter()
for _ in range(n):
    t0 = time.perf_counter()
    status, body = get()
    times.append(time.perf_counter() - t0)
    if (status, body) != first:
        sys.exit(f"load: answer {status}, {len(body)} bytes differs")
total = time.perf_counter() - start
ms = sorted(t * 1000 for t in times)
print(f"load: {n} requests for {url}, {len(first[1])} bytes each, "
      f"one at a time")
print(f"load: {total:.2f} s, {n / total:.1f} requests/s")
print(f"load: latency median {statistics.median(ms):.2f} ms, "
      f"min {ms[0]:.2f} ms, 90th percentile {ms[int(0.9 * n) - 1]:.2f} ms, "
      f"max {ms[-1]:.2f} ms")
