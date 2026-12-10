"""Read ESP32 USB serial logs and show the latest 15,000 lines in a local browser."""

import argparse
from collections import deque
from datetime import datetime
from glob import glob
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from queue import Empty, Queue
from select import select
from threading import Event, Lock, Thread
from time import time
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
        self.released = False

    def add(self, data):
        stamp = datetime.now().astimezone().isoformat(timespec="milliseconds")
        text = data.removesuffix(b"\r").decode("utf-8", errors="replace")
        with self.lock:
            self.latest += 1
            self.lines.append((self.latest, stamp, text))

    def set_status(self, message, connected=False, *, released=False):
        with self.lock:
            self.status = message
            self.connected = connected
            self.released = released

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
                "released": self.released,
                "status": self.status,
            }


def read_serial(port, baud, buffer, stop, outbox):
    fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
    original = None
    pending = bytearray()
    clock_sent = False
    try:
        original = termios.tcgetattr(fd)
        tty.setraw(fd, termios.TCSANOW)
        attrs = termios.tcgetattr(fd)
        attrs[2] |= termios.CLOCAL | termios.CREAD
        attrs[4] = attrs[5] = baud
        termios.tcsetattr(fd, termios.TCSANOW, attrs)
        buffer.set_status(port, connected=True)
        while not stop.is_set():
            # Bytes queued by the page are written from this thread: the fd is
            # not shared, so the writer never races the reader.
            while True:
                try:
                    payload = outbox.get_nowait()
                except Empty:
                    break
                try:
                    os.write(fd, payload)
                except (BlockingIOError, OSError):
                    pass  # A dropped keystroke is better than a dead reader.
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
            for line in (bytes(pending), *parts[1:-1]):
                buffer.add(line)
                line = line.removesuffix(b"\r")
                if line.startswith(b"VOICE clock synced"):
                    clock_sent = True
                # Older work 4 builds announce readiness or print resource readings without requesting a clock.
                legacy_ready = line == b"VOICE ready" or line.startswith(b"VOICE resource stage=")
                if line == b"VOICE clock request" or (legacy_ready and not clock_sent):
                    stamp = f"T{int(time())}\n".encode("ascii")
                    try:
                        clock_sent = os.write(fd, stamp) == len(stamp)
                    except BlockingIOError:
                        pass  # The next request or resource line can retry.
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


def serial_worker(port, baud, buffer, stop, outbox):
    while not stop.is_set():
        ports = [port] if port else [path for pattern in PORT_PATTERNS for path in glob(pattern)]
        if not ports:
            buffer.set_status("等待 ESP32 连接")
        elif len(ports) > 1:
            buffer.set_status("发现多个串口，请用 --port 指定一个")
        else:
            try:
                read_serial(ports[0], baud, buffer, stop, outbox)
            except (OSError, termios.error) as error:
                buffer.set_status(f"{ports[0]} · {error} · 正在重连")
        stop.wait(1)


class SerialReader:
    def __init__(self, port, baud, buffer):
        self.port = port
        self.baud = baud
        self.buffer = buffer
        self.lock = Lock()
        self.stop = Event()
        self.worker = None
        self.outbox = Queue()

    def connect(self):
        with self.lock:
            if self.worker is None:
                self.stop.clear()
                self.buffer.set_status("正在查找 ESP32")
                self.worker = Thread(
                    target=serial_worker,
                    args=(self.port, self.baud, self.buffer, self.stop, self.outbox),
                    daemon=True,
                )
                self.worker.start()

    def release(self):
        with self.lock:
            if self.worker is not None:
                self.stop.set()
                self.worker.join()
                self.worker = None
            while True:
                try:
                    self.outbox.get_nowait()
                except Empty:
                    break
            self.buffer.set_status("串口已释放，可以烧录", released=True)

    def send(self, text):
        """Queue bytes for the device. Short printable ASCII only."""
        if not isinstance(text, str) or not text or len(text) > 64:
            return False
        if any(not (0x20 <= ord(char) <= 0x7E or char == "\n") for char in text):
            return False
        with self.lock:
            if self.worker is None or not self.buffer.connected:
                return False
            self.outbox.put(text.encode("ascii"))
        return True


def handler_for(buffer, reader, html):
    class Handler(BaseHTTPRequestHandler):
        def has_local_host(self):
            port = self.server.server_port
            return self.headers.get("Host") in (f"127.0.0.1:{port}", f"localhost:{port}")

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
            if not self.has_local_host():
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

        def do_POST(self):
            if not self.has_local_host() or self.headers.get("Origin") != f"http://{self.headers['Host']}":
                self.send_error(403)
                return
            if self.path == "/api/serial/release":
                reader.release()
            elif self.path == "/api/serial/connect":
                reader.connect()
            elif self.path == "/api/serial/send":
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                except ValueError:
                    self.send_error(400)
                    return
                if length <= 0 or length > 256:
                    self.send_error(400)
                    return
                try:
                    payload = json.loads(self.rfile.read(length).decode("utf-8"))
                    data = payload.get("data") if isinstance(payload, dict) else None
                except (ValueError, UnicodeDecodeError):
                    self.send_error(400)
                    return
                if not reader.send(data):
                    # Serial released, or the text is not short printable ASCII.
                    self.send_error(409)
                    return
            else:
                self.send_error(404)
                return
            self.send_response(204)
            self.end_headers()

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
    reader = SerialReader(args.port, baud, buffer)
    handler = handler_for(buffer, reader, PAGE.read_bytes())
    with ThreadingHTTPServer(("127.0.0.1", args.http_port), handler) as server:
        reader.connect()
        print(f"ESP32 日志 · http://127.0.0.1:{server.server_port}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            reader.release()


if __name__ == "__main__":
    main()
