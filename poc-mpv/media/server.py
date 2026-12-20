import os, re, secrets, threading, time
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler

ROOT = os.path.dirname(os.path.abspath(__file__))
TYPES = {".ts": "video/mp2t", ".mkv": "video/x-matroska"}
LOCK = threading.Lock()
ACTIVE = {"n": 0, "max": 0}


def track(delta):
    with LOCK:
        ACTIVE["n"] += delta
        ACTIVE["max"] = max(ACTIVE["max"], ACTIVE["n"])
        n, mx = ACTIVE["n"], ACTIVE["max"]
    print(f"{time.strftime('%H:%M:%S')} edge {'open ' if delta > 0 else 'close'} active={n} max={mx}" + ("  <-- OVERLAP" if n > 1 else ""), flush=True)


class H(BaseHTTPRequestHandler):
    def log_message(self, fmt, *a):
        print("%s %s" % (self.command, self.path[:90]), flush=True)

    def do_GET(self):
        m = re.match(r"^/(live|movie)/([\w.-]+)$", self.path)
        if m:
            self.send_response(302)
            self.send_header("Location", f"/edge/{m.group(2)}?token={secrets.token_hex(16)}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        m = re.match(r"^/edge/([\w.-]+)\?token=\w+$", self.path)
        if not m or not os.path.isfile(os.path.join(ROOT, m.group(1))):
            self.send_error(404)
            return
        path = os.path.join(ROOT, m.group(1))
        size = os.path.getsize(path)
        start, end = 0, size - 1
        rng = self.headers.get("Range")
        if rng:
            a, _, b = rng.replace("bytes=", "").partition("-")
            start = int(a) if a else size - int(b)
            end = int(b) if a and b else size - 1
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        else:
            self.send_response(200)
        self.send_header("Content-Type", TYPES.get(os.path.splitext(path)[1], "application/octet-stream"))
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end - start + 1))
        self.end_headers()
        track(1)
        try:
            self.stream(path, start, end)
        finally:
            track(-1)

    def stream(self, path, start, end):
        with open(path, "rb") as f:
            f.seek(start)
            left = end - start + 1
            try:
                while left > 0:
                    chunk = f.read(min(1 << 16, left))
                    if not chunk:
                        break
                    self.wfile.write(chunk)
                    left -= len(chunk)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass


if __name__ == "__main__":
    import sys
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
    print(f"serving on http://127.0.0.1:{port}", flush=True)
    ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
