#!/usr/bin/env python3
"""Sets the frame rate of the Fusion titles inside an exported bin (.drb).

    python3 set_template_rate.py caption-bin.drb                       # 60 fps
    python3 set_template_rate.py old.drb --output new.drb --version 2026-12-22

A title can only be placed with a whole number of its own frames, so one at 60 fps
reaches every length on every timeline and one at 24 or 30 does not. Resolve has no
call to change the rate of a title that exists. An exported bin is a zip file, and
the rate, the length and the name of each title are in a small protobuf message in
its XML, which is what this changes. `--version` also renames the AutoSubs captions,
so the app replaces the ones that projects already have.

Tested with bins exported by Resolve 21.0.4.5. Anything it doesn't know is an error,
and the file stays as it was.
"""

import argparse
import re
import struct
import sys
import zipfile
from pathlib import Path

CAPTION_NAME = re.compile(r"AutoSubs Caption \d{4}-\d\d-\d\d")
TITLE = re.compile(r"(<Sm2MpGenerator [^>]*>\s*<FieldsBlob>)([0-9a-f]+)(</FieldsBlob>)")

# Fields of a title's message.
IDENTITY, RATE, LENGTH = 1, 3, 5
# Fields inside those.
NAME_IN_IDENTITY, VALUE_IN_RATE = 2, 1

VARINT, FIXED64, BYTES = 0, 1, 2
RAW, ZSTD = 0x80, 0x81


def read_varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        value |= (byte & 0x7F) << shift
        shift, at = shift + 7, at + 1
        if not byte & 0x80:
            return value, at


def write_varint(value):
    out = bytearray()
    while value > 0x7F:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def decode(data):
    """The fields of a protobuf message as (number, wire type, value)."""
    fields, at = [], 0
    while at < len(data):
        key, at = read_varint(data, at)
        number, wire = key >> 3, key & 7
        if wire == VARINT:
            value, at = read_varint(data, at)
        elif wire == FIXED64:
            value, at = data[at:at + 8], at + 8
        elif wire == BYTES:
            size, at = read_varint(data, at)
            value, at = data[at:at + size], at + size
        else:
            raise ValueError(f"unknown wire type {wire}")
        fields.append((number, wire, value))
    return fields


def encode(fields):
    out = b""
    for number, wire, value in fields:
        out += write_varint(number << 3 | wire)
        if wire == VARINT:
            out += write_varint(value)
        else:
            out += (write_varint(len(value)) if wire == BYTES else b"") + value
    return out


def unpack(blob):
    """The message in a FieldsBlob: version, size, how it is packed, message."""
    version, size, packing = struct.unpack(">IIB", blob[:9])
    body = blob[9:]
    if version != 2 or size != len(body) + 1 or packing not in (RAW, ZSTD):
        raise ValueError(f"unknown blob: version {version}, packing {packing:#x}")
    if packing == RAW:
        return body
    # Messages this small are a zstd frame with one uncompressed block.
    if body[:5] != bytes.fromhex("28b52ffd20"):
        raise ValueError("unknown zstd frame")
    length, block = body[5], int.from_bytes(body[6:9], "little")
    if block & 7 != 1 or block >> 3 != length or len(body) != 9 + length:
        raise ValueError("the zstd frame is compressed")
    return body[9:]


def change_title(blob, rate, version):
    fields = decode(unpack(blob))
    old_rate = next(struct.unpack("<d", decode(v)[0][2])[0] for n, w, v in fields if (n, w) == (RATE, BYTES))
    out, name, lengths = [], "", []
    for number, wire, value in fields:
        if (number, wire) == (IDENTITY, BYTES):
            inner = decode(value)
            name = next(v.decode() for n, w, v in inner if (n, w) == (NAME_IN_IDENTITY, BYTES))
            if version:
                name = CAPTION_NAME.sub(f"AutoSubs Caption {version}", name)
            value = encode([(n, w, name.encode() if (n, w) == (NAME_IN_IDENTITY, BYTES) else v) for n, w, v in inner])
        elif (number, wire) == (RATE, BYTES):
            inner = decode(value)
            if inner[0][:2] != (VALUE_IN_RATE, FIXED64):
                raise ValueError("the rate is not where it was")
            value = encode([(VALUE_IN_RATE, FIXED64, struct.pack("<d", rate)), *inner[1:]])
        elif (number, wire) == (LENGTH, VARINT):
            lengths = [value, round(value * rate / old_rate)]
            value = lengths[1]
        out.append((number, wire, value))
    print(f"{name}: {old_rate:g} -> {rate:g} fps, {' -> '.join(map(str, lengths))} frames")
    message = encode(out)
    return struct.pack(">IIB", 2, len(message) + 1, RAW) + message


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("bin", type=Path)
    parser.add_argument("--rate", type=float, default=60)
    parser.add_argument("--version", help="date for the name of the captions, like 2026-12-22")
    parser.add_argument("--output", type=Path, help="where to write; the same file without it")
    args = parser.parse_args()
    if args.version and not re.fullmatch(r"\d{4}-\d\d-\d\d", args.version):
        parser.error("the version is a date like 2026-12-22")

    changed, entries = 0, []
    with zipfile.ZipFile(args.bin) as source:
        for info in source.infolist():
            data = source.read(info)
            if info.filename.endswith("MpFolder.xml"):
                text, count = TITLE.subn(
                    lambda m: m[1] + change_title(bytes.fromhex(m[2]), args.rate, args.version).hex() + m[3],
                    data.decode("utf-8"))
                if args.version:
                    text = CAPTION_NAME.sub(f"AutoSubs Caption {args.version}", text)
                changed, data = changed + count, text.encode("utf-8")
            entries.append((info, data))
    if not changed:
        sys.exit("There is no title in that bin")

    target = args.output or args.bin
    with zipfile.ZipFile(target.with_suffix(".tmp"), "w") as result:
        for info, data in entries:
            result.writestr(info, data)
    target.with_suffix(".tmp").replace(target)
    print(f"Wrote {target}")


if __name__ == "__main__":
    main()
