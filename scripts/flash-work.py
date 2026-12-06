"""Flash the built ESP32-S3 firmware selected in default-work.txt."""

import argparse
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
FLASH_SIZE = 16 * 1024 * 1024
SECTOR_SIZE = 0x1000
PARTITION_TABLE_OFFSET = 0x8000
PARTITION_ENTRY = struct.Struct("<HBBII16sI")


def run(*command, **kwargs):
    return subprocess.run(command, cwd=ROOT, check=True, **kwargs)


def detect_port():
    if shutil.which("espflash") is None:
        raise ValueError("Pass --port explicitly or install espflash for automatic port detection.")
    result = run("espflash", "list-ports", "--skip-update-check", "--name-only", capture_output=True, text=True)
    ports = list(dict.fromkeys(line.strip() for line in result.stdout.splitlines() if line.strip()))
    # macOS can list both the callout and dial-in device for one USB port.
    ports = [
        port for port in ports
        if not (port.startswith("/dev/tty.") and port.replace("/dev/tty.", "/dev/cu.", 1) in ports)
    ]
    if len(ports) != 1:
        found = ", ".join(ports) or "none"
        raise ValueError(f"Expected one development board serial port; found {found}. Use --port to choose it.")
    return ports[0]


def check_port_available(port):
    lsof = shutil.which("lsof")
    if lsof is None or not port.startswith("/"):
        return
    # Check the other macOS name too. It can be open independently of the callout name.
    devices = [port]
    if port.startswith("/dev/cu."):
        devices.append(port.replace("/dev/cu.", "/dev/tty.", 1))
    elif port.startswith("/dev/tty."):
        devices.append(port.replace("/dev/tty.", "/dev/cu.", 1))
    result = subprocess.run([lsof, "-t", *devices], capture_output=True, text=True)
    if result.stdout.strip():
        raise ValueError(f"Serial port {port} is in use. Release it in the log viewer and retry.")


def find_esptool(explicit):
    if explicit is not None:
        return explicit.expanduser().resolve()
    if executable := shutil.which("esptool"):
        return executable
    if sys.platform == "darwin":
        arduino_tools = Path.home() / "Library/Arduino15/packages/esp32/tools/esptool_py"
        candidates = [
            path for path in arduino_tools.glob("*/esptool") if path.is_file() and os.access(path, os.X_OK)
        ]
        if candidates:
            return max(candidates, key=lambda path: tuple(map(int, re.findall(r"\d+", path.parent.name))))
    raise ValueError("Install esptool 5.3 or pass --esptool with the path to the Arduino esptool executable.")


def voice_segments(image):
    table_end = PARTITION_TABLE_OFFSET + SECTOR_SIZE
    table = image[PARTITION_TABLE_OFFSET:table_end]
    if image[:1] != b"\xe9" or len(table) != SECTOR_SIZE:
        raise ValueError("Invalid work 4 bootloader or partition table. Rebuild with scripts/build-work.py.")

    partitions = {}
    for magic, _, _, start, size, label, _ in PARTITION_ENTRY.iter_unpack(table):
        if magic != 0x50AA:
            break
        partitions[label.rstrip(b"\0")] = (start, size)
    if b"factory" not in partitions or b"model" not in partitions:
        raise ValueError("The work 4 image needs both factory and model partitions.")
    app_start, app_size = partitions[b"factory"]
    model_start, model_size = partitions[b"model"]
    ordered = (
        table_end <= app_start < app_start + app_size <= model_start
        < len(image) <= model_start + model_size <= FLASH_SIZE
    )
    aligned = all(value % SECTOR_SIZE == 0 for value in (app_start, app_size, model_start, model_size))
    if not (ordered and aligned and image[app_start:app_start + 1] == b"\xe9"):
        raise ValueError("Invalid work 4 application or model layout. Rebuild with scripts/build-work.py.")

    # Keep the final application sector intact and omit the unused sectors between partitions.
    app = image[app_start:app_start + app_size]
    used = len(app.rstrip(b"\xff"))
    app_end = (used + SECTOR_SIZE - 1) // SECTOR_SIZE * SECTOR_SIZE
    data = ((app_start, app[:app_end]), (model_start, image[model_start:]))
    startup = ((0, image[:PARTITION_TABLE_OFFSET]), (PARTITION_TABLE_OFFSET, table))
    return data, startup


def flash_voice(image, port, esptool):
    data, startup = voice_segments(image.read_bytes())
    base = (esptool, "--chip", "esp32s3", "--port", port, "--baud", "115200")
    with tempfile.TemporaryDirectory() as staging:
        # Verify the application and model before changing what the bootloader starts.
        for segments, reset in ((data, "no-reset"), (startup, "watchdog-reset")):
            options = []
            for address, payload in segments:
                path = Path(staging) / f"segment-{address:x}.bin"
                path.write_bytes(payload)
                options.extend((hex(address), path))
            run(*base, "--after", reset, "write-flash", "--no-compress", "--skip-flashed", *options)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", help="serial port to use when automatic detection is unavailable")
    parser.add_argument("--esptool", type=Path, help="path to esptool 5.3 or newer for work 4")
    args = parser.parse_args()
    work = (ROOT / "default-work.txt").read_text(encoding="utf-8").strip()
    if work not in ("1", "2", "3", "4"):
        parser.error("default-work.txt must contain one number from 1 through 4")
    image = ROOT / "target" / "default-work" / f"work-{work}.bin"
    if not image.is_file() or image.stat().st_size == 0:
        raise ValueError(f"Firmware image missing or empty: {image}. Run python3 scripts/build-work.py first.")
    port = args.port or detect_port()
    check_port_available(port)

    print(f"Flashing work {work} on {port} from {image}", flush=True)
    if work == "4":
        flash_voice(image, port, find_esptool(args.esptool))
    else:
        run("espflash", "write-bin", "--chip", "esp32s3", "--port", port, "0x0", image)
    message = f"Flashed work {work} on {port}."
    if sys.stdout.isatty() and not os.environ.get("NO_COLOR"):
        message = f"\x1b[32m{message}\x1b[0m"
    print(message)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        print("Flash interrupted. Run scripts/flash-work.py again to retry.", file=sys.stderr)
        sys.exit(130)
    except subprocess.CalledProcessError as error:
        sys.exit(f"Flash failed: {Path(error.cmd[0]).name} exited with status {error.returncode}.")
    except (OSError, ValueError) as error:
        sys.exit(f"Flash failed: {error}")
