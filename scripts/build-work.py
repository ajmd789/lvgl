"""Build the ESP32-S3 firmware selected in default-work.txt."""

import argparse
import json
import os
from pathlib import Path
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
SKETCH = ROOT / "prototypes" / "voice_commands"
VOICE_DEPS = ROOT / ".voice-deps"
MAC_ARDUINO_CLI = Path(
    "/Applications/Arduino IDE.app/Contents/Resources/app/lib/backend/resources/arduino-cli"
)
VOICE_FQBN = (
    "esp32:esp32:esp32s3:PSRAM=opi,FlashSize=16M,"
    "USBMode=hwcdc,CDCOnBoot=cdc,PartitionScheme=huge_app"
)
FLASH_SIZE = 16 * 1024 * 1024
PARTITION_TABLE_OFFSET = 0x8000
PARTITION_ENTRY = struct.Struct("<HBBII16sI")


def run(*argv):
    subprocess.run(argv, cwd=ROOT, check=True)


def build_rust(output):
    arch = "xtensa-esp32s3-none-elf"
    run("cargo", "build", "--release", "--target", arch, "--target-dir", TARGET)
    elf = TARGET / arch / "release" / "gc9a01-esp32s3"
    run(
        "espflash", "save-image", "--chip", "esp32s3", "--flash-size", "16mb",
        "--merge", "--skip-padding", "--skip-update-check", elf, output,
    )


def voice_image(build_dir, model, output):
    bootloader = (build_dir / "voice_commands.ino.bootloader.bin").read_bytes()
    table = (build_dir / "voice_commands.ino.partitions.bin").read_bytes()
    parts = {}
    for magic, _, _, offset, size, label, _ in PARTITION_ENTRY.iter_unpack(table):
        if magic != 0x50AA:
            break
        parts[label.rstrip(b"\0")] = (offset, size)

    segments = [
        (0, PARTITION_TABLE_OFFSET, bootloader),
        (PARTITION_TABLE_OFFSET, 0x1000, table),
    ]
    for label, path in ((b"factory", build_dir / "voice_commands.ino.bin"), (b"model", model)):
        if label not in parts:
            raise ValueError(f"missing {label.decode()} partition")
        offset, size = parts[label]
        segments.append((offset, size, path.read_bytes()))

    # The Arduino upload recipe targets 0x10000. Use the actual partition
    # addresses so both the application and the model are visible at startup.
    image = bytearray()
    for offset, limit, content in sorted(segments):
        if not content or len(content) > limit or offset < len(image) or offset + limit > FLASH_SIZE:
            raise ValueError(f"invalid firmware segment at {offset:#x}")
        image.extend(b"\xff" * (offset - len(image)))
        image.extend(content)
    output.write_bytes(image)


def voice_wifi_flags(staging):
    names = ("WIFI_SSID", "WIFI_PASS")
    values = {}
    local_config = ROOT / ".env.local"
    if local_config.is_file():
        for line in local_config.read_text(encoding="utf-8").splitlines():
            key, equals, value = line.strip().removeprefix("export ").partition("=")
            key = key.strip()
            if equals and key in names and key not in os.environ:
                if value[:1].isspace() and value.lstrip().startswith("#"):
                    values[key] = ""
                    continue
                try:
                    words = shlex.split(value)
                except ValueError:
                    raise ValueError(f"Invalid quoting for {key} in .env.local.") from None
                if len(words) > 1 and not words[1].startswith("#"):
                    raise ValueError(f"Quote the value of {key} in .env.local.")
                values[key] = words[0] if words else ""
    ssid, password = (os.environ.get(key, values.get(key, "")) for key in names)
    if not ssid:
        return None

    config = staging / "voice_clock_config.h"
    # An include path keeps the credentials out of command lines and build logs.
    with config.open("x", encoding="ascii") as header:
        config.chmod(0o600)
        header.write("#pragma once\n")
        for key, value in (("kVoiceClockSsid", ssid), ("kVoiceClockPass", password)):
            literal = "".join(f"\\{byte:03o}" for byte in value.encode("utf-8"))
            header.write(f'static constexpr char {key}[] = "{literal}";\n')
    return f"compiler.cpp.extra_flags=-DVOICE_CLOCK_WIFI -I {json.dumps(str(staging), ensure_ascii=False)}"


def build_voice(args, output):
    cli = args.arduino_cli or shutil.which("arduino-cli")
    if cli is None and sys.platform == "darwin" and MAC_ARDUINO_CLI.is_file():
        cli = MAC_ARDUINO_CLI
    if cli is None:
        raise ValueError("Arduino CLI not found. Install it or pass --arduino-cli.")

    # Arduino CLI can recreate the build directory. Protect its parent so
    # compiled objects containing the local Wi-Fi configuration stay private.
    voice_target = TARGET / "voice-commands"
    voice_target.mkdir(mode=0o700, parents=True, exist_ok=True)
    voice_target.chmod(0o700)
    build_dir = voice_target / "build"
    build_dir.mkdir(exist_ok=True)
    # Arduino CLI may clear its build directory when configuration changes.
    model = output.with_name("cn-model.bin")
    run(sys.executable, SKETCH / "tools" / "pack_models.py", args.esp_sr_archive, model)
    command = [
        cli, "compile", "--fqbn", VOICE_FQBN,
        "--build-path", build_dir, "--build-property", "upload.maximum_size=3145728",
    ]
    libraries = args.arduino_libraries
    if libraries is None and (VOICE_DEPS / "libraries").is_dir():
        libraries = VOICE_DEPS / "libraries"
    if libraries is not None:
        command.extend(("--libraries", libraries))
    wifi_flags = voice_wifi_flags(output.parent)
    if wifi_flags:
        command.extend(("--build-property", wifi_flags))
    run(*command, SKETCH)
    voice_image(build_dir, model, output)


def print_status(message, *, failed=False):
    stream, color = (sys.stderr, 31) if failed else (sys.stdout, 32)
    if stream.isatty() and not os.environ.get("NO_COLOR"):
        message = f"\x1b[{color}m{message}\x1b[0m"
    print(message, file=stream)


class BuildArgumentParser(argparse.ArgumentParser):
    def error(self, message):
        self.print_usage(sys.stderr)
        print_status(f"{self.prog}: error: {message}", failed=True)
        self.exit(2)


def main():
    parser = BuildArgumentParser(description=__doc__)
    parser.add_argument("--arduino-cli", type=Path, help="path to Arduino CLI for work 4")
    parser.add_argument("--arduino-libraries", type=Path, help="additional Arduino library directory")
    parser.add_argument("--esp-sr-archive", type=Path, help="official ESP-SR 2.4.6 ZIP for work 4")
    args = parser.parse_args()
    work = (ROOT / "default-work.txt").read_text(encoding="utf-8").strip()
    if work not in ("1", "2", "3", "4"):
        parser.error("default-work.txt must contain one number from 1 through 4")
    # Resolve CLI arguments before invoking tools from the repository root.
    if args.arduino_cli:
        args.arduino_cli = args.arduino_cli.resolve()
    if args.esp_sr_archive:
        args.esp_sr_archive = args.esp_sr_archive.resolve()
    else:
        args.esp_sr_archive = VOICE_DEPS / "esp-sr-2.4.6.zip"
        if not args.esp_sr_archive.is_file():
            legacy_archive = TARGET / "voice-commands" / args.esp_sr_archive.name
            if legacy_archive.is_file():
                args.esp_sr_archive = legacy_archive
    if args.arduino_libraries:
        args.arduino_libraries = args.arduino_libraries.resolve()
    if work == "4" and not args.esp_sr_archive.is_file():
        parser.error(f"ESP-SR archive missing: {args.esp_sr_archive}. See the work 4 README.")

    output = TARGET / "default-work" / f"work-{work}.bin"
    output.parent.mkdir(parents=True, exist_ok=True)
    # Keep generated binaries private because a Rust image can contain Wi-Fi credentials.
    with tempfile.TemporaryDirectory(dir=output.parent) as staging:
        pending = Path(staging) / output.name
        if work == "4":
            build_voice(args, pending)
        else:
            build_rust(pending)
        pending.chmod(0o600)
        pending.replace(output)
    print_status(f"Built work {work}: {output}")
    print("To flash this image to the ESP32-S3, run python3 scripts/flash-work.py.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print_status(f"Build failed: {error}", failed=True)
        sys.exit(1)
