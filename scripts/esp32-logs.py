"""Read ESP32 USB serial logs and show the latest 15,000 lines in a local browser."""

import argparse
from collections import deque
from datetime import datetime
from glob import glob
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from select import select
from threading import Event, Lock, Thread
import termios
import tty
from urllib.parse import parse_qs, urlsplit
from uuid import uuid4


LIMIT = 15_000
PAGE = Path(__file__).with_suffix(".html")
PORT_PATTERNS = ("/dev/cu.usbmodem*", "/dev/cu.usbserial*", "/dev/ttyACM*", "/dev/ttyUSB*")


class LogBuffer:
    def __init__(self):
        self.lock = Lock()
        self.lines = deque(maxlen=LIMIT)
        self.stream = uuid4().hex
        self.latest = 0
        self.status = "正在查找 ESP32"
        self.connected = False

    def add(self, data):
        stamp = datetime.now().astimezone().isoformat(timespec="milliseconds")
        text = data.removesuffix(b"\r").decode("utf-8", errors="replace")
        with self.lock:
            self.latest += 1
            self.lines.append((self.latest, stamp, text))

    def set_status(self, message, connected=False):
        with self.lock:
            self.status = message
            self.connected = connected

    def snapshot(self, after, stream):
        with self.lock:
            first = self.lines[0][0] if self.lines else self.latest + 1
            reset = stream != self.stream or not first - 1 <= after <= self.latest
            if reset:
                entries = list(self.lines)
            elif after == self.latest:
                entries = []
            else:
                entries = [entry for entry in self.lines if entry[0] > after]
            return {
                "entries": entries,
                "stream": self.stream,
                "latest": self.latest,
                "retained": len(self.lines),
                "limit": LIMIT,
                "reset": reset,
                "connected": self.connected,
                "status": self.status,
            }


def read_serial(port, baud, buffer, stop):
    fd = os.open(port, os.O_RDONLY | os.O_NOCTTY | os.O_NONBLOCK)
    original = None
    pending = bytearray()
    try:
        original = termios.tcgetattr(fd)
        tty.setraw(fd, termios.TCSANOW)
        attrs = termios.tcgetattr(fd)
        attrs[2] |= termios.CLOCAL | termios.CREAD
        attrs[4] = attrs[5] = baud
        termios.tcsetattr(fd, termios.TCSANOW, attrs)
        buffer.set_status(port, connected=True)
        while not stop.is_set():
            if not select([fd], [], [], 0.25)[0]:
                if not os.path.exists(port):
                    raise OSError("USB 已断开")
                continue
            try:
                data = os.read(fd, 8192)
            except BlockingIOError:
                continue
            if not data:
                raise OSError("USB 已断开")
            parts = data.split(b"\n")
            if len(parts) == 1:
                pending.extend(parts[0])
                continue
            pending.extend(parts[0])
            buffer.add(pending)
            for line in parts[1:-1]:
                buffer.add(line)
            pending = bytearray(parts[-1])
    finally:
        if pending:
            buffer.add(pending)
        if original is not None:
            try:
                termios.tcsetattr(fd, termios.TCSANOW, original)
            except (OSError, termios.error):
                pass
        os.close(fd)


def serial_worker(port, baud, buffer, stop):
    while not stop.is_set():
        ports = [port] if port else [path for pattern in PORT_PATTERNS for path in glob(pattern)]
        if not ports:
            buffer.set_status("等待 ESP32 连接")
        elif len(ports) > 1:
            buffer.set_status("发现多个串口，请用 --port 指定一个")
        else:
            try:
                read_serial(ports[0], baud, buffer, stop)
            except (OSError, termios.error) as error:
                buffer.set_status(f"{ports[0]} · {error} · 正在重连")
        stop.wait(1)


def handler_for(buffer, html):
    class Handler(BaseHTTPRequestHandler):
        def send_body(self, content, kind, filename=None):
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            if filename:
                self.send_header("Content-Disposition", f'attachment; filename="{filename}"')
            self.end_headers()
            self.wfile.write(content)

        def do_GET(self):
            port = self.server.server_port
            if self.headers.get("Host") not in (f"127.0.0.1:{port}", f"localhost:{port}"):
                self.send_error(403)
                return
            url = urlsplit(self.path)
            if url.path == "/":
                self.send_body(html, "text/html; charset=utf-8")
            elif url.path == "/api/logs":
                query = parse_qs(url.query)
                try:
                    after = int(query.get("after", ["0"])[0])
                except ValueError:
                    self.send_error(400)
                    return
                stream = query.get("stream", [""])[0]
                data = json.dumps(buffer.snapshot(after, stream), ensure_ascii=False)
                self.send_body(data.encode("utf-8"), "application/json; charset=utf-8")
            elif url.path == "/logs.txt":
                lines = buffer.snapshot(0, "")["entries"]
                data = "".join(f"{stamp} {text}\n" for _, stamp, text in lines)
                self.send_body(data.encode("utf-8"), "text/plain; charset=utf-8", "esp32-logs.txt")
            else:
                self.send_error(404)

        def log_message(self, *_):
            pass

    return Handler


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", help="serial device, e.g. /dev/cu.usbmodem1101")
    parser.add_argument("--baud", type=int, default=115200)
    parser.add_argument("--http-port", type=int, default=8765)
    args = parser.parse_args()
    baud = getattr(termios, f"B{args.baud}", None)
    if baud is None:
        parser.error(f"unsupported serial baud rate: {args.baud}")
    buffer = LogBuffer()
    stop = Event()
    with ThreadingHTTPServer(("127.0.0.1", args.http_port), handler_for(buffer, PAGE.read_bytes())) as server:
        worker = Thread(target=serial_worker, args=(args.port, baud, buffer, stop), daemon=True)
        worker.start()
        print(f"ESP32 日志 · http://127.0.0.1:{server.server_port}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            stop.set()
            worker.join()


if __name__ == "__main__":
    main()
