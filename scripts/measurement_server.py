"""HTTP measurement endpoint for NetBoost development and private-network testing."""
import argparse
import json
import time
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAYLOAD = bytes(64 * 1024)
DOWNLOAD_BYTES = 2_100_000
MAX_UPLOAD = 8_000_000


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(15)

    def do_GET(self):
        if self.path != "/download":
            self.send_error(HTTPStatus.NOT_FOUND)
            return
        self.send_response(HTTPStatus.OK)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(DOWNLOAD_BYTES))
        self.end_headers()
        try:
            for pos in range(0, DOWNLOAD_BYTES, len(PAYLOAD)):
                self.wfile.write(PAYLOAD[: min(len(PAYLOAD), DOWNLOAD_BYTES - pos)])
        except (TimeoutError, BrokenPipeError, ConnectionResetError):
            pass

    def do_POST(self):
        if self.path != "/upload":
            self.send_error(HTTPStatus.NOT_FOUND)
            return
        try:
            length = int(self.headers.get("Content-Length", ""))
        except ValueError:
            self.send_error(HTTPStatus.LENGTH_REQUIRED)
            return
        if not 0 < length <= MAX_UPLOAD:
            self.send_error(HTTPStatus.REQUEST_ENTITY_TOO_LARGE)
            return
        received = 0
        deadline = time.monotonic() + 15
        while received < length:
            remaining_time = deadline - time.monotonic()
            if remaining_time <= 0:
                self.send_error(HTTPStatus.REQUEST_TIMEOUT)
                return
            self.connection.settimeout(remaining_time)
            try:
                chunk = self.rfile.read(min(64 * 1024, length - received))
            except TimeoutError:
                self.send_error(HTTPStatus.REQUEST_TIMEOUT)
                return
            if not chunk:
                self.send_error(HTTPStatus.BAD_REQUEST, "Incomplete body")
                return
            received += len(chunk)
        body = json.dumps({"bytes_received": received}).encode()
        self.send_response(HTTPStatus.OK)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8765)
    args = parser.parse_args()
    with ThreadingHTTPServer((args.bind, args.port), Handler) as server:
        server.serve_forever()
