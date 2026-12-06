"""Build a Chinese ESP-SR partition from the unmodified 2.4.6 registry archive."""
import argparse
import hashlib
from pathlib import Path
import struct
import zipfile

ARCHIVE_SHA256 = "ff62d14b5a00ee840398ff86074da63f337a0ec2ff7cf5311e122d2792ba4acb"
MODEL_FILES = {
    "vadnet_model/vadnet1_medium": ("_MODEL_INFO_", "vadn1_index", "vadn1_data"),
    "multinet_model/mn7_cn": ("_MODEL_INFO_", "vocab", "mn7_index", "mn7_data"),
}


def pack(archive):
    with archive.open("rb") as stream:
        digest = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != ARCHIVE_SHA256:
        raise ValueError("Expected the ESP-SR 2.4.6 registry ZIP; SHA-256 mismatch")
    with zipfile.ZipFile(archive) as source:
        models = {
            Path(folder).name: [(name, source.read(f"model/{folder}/{name}")) for name in names]
            for folder, names in MODEL_FILES.items()
        }
    # Missing or empty startup lists crash ESP-SR 2.4.6. The legacy loader
    # skips this record, and the app installs the BPE grammar before listening.
    # A warning-free accepted startup row regressed on-device recognition.
    models["fst"] = [("commands_cn.txt", "2,hun da ren,▁hun ▁da ▁ren\n".encode("utf-8"))]
    # ESP-SR pack_model.py format: fixed-width directory, then raw model data.
    offset = 4 + sum(36 + 40 * len(files) for files in models.values())
    header = bytearray(struct.pack("<I", len(models)))
    content = bytearray()
    for name, files in models.items():
        header.extend(struct.pack("<32sI", name.encode("ascii"), len(files)))
        for filename, blob in files:
            header.extend(struct.pack("<32sII", filename.encode("ascii"), offset + len(content), len(blob)))
            content.extend(blob)
    assert len(header) == offset
    return header + content


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    image = pack(args.archive)
    args.output.write_bytes(image)
    print(f"{len(image)} bytes; SHA-256 {hashlib.sha256(image).hexdigest()}")
