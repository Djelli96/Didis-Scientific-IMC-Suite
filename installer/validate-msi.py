#!/usr/bin/env python3
"""Portable, dependency-free static gate for this project's x64 MSI releases.

Checks the compound-file container and raw SummaryInformation property types,
including the explicit ANSI codepage 1252 required by our release recipes. The
database string-pool codepage is independent and is deliberately not restricted.
This focused check does not replace native Windows Installer open/install tests.

Microsoft specifications used for the checks:
https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/05060311-bfce-4b12-874d-71fd4ce63aea
https://learn.microsoft.com/en-us/windows/win32/msi/summary-information-stream-property-set
https://learn.microsoft.com/en-us/windows/win32/msi/codepage-summary
https://learn.microsoft.com/en-us/windows/win32/msi/64-bit-windows-installer-packages
https://learn.microsoft.com/en-us/windows/win32/msi/revision-number-summary
https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-ucoderef/28fefe92-d66c-4b03-90a9-97b473223d43
"""

import argparse
import hashlib
from pathlib import Path
import re
import struct
import sys
import uuid


FREE = 0xFFFFFFFF
END = 0xFFFFFFFE
FAT_SECTOR = 0xFFFFFFFD
DIFAT_SECTOR = 0xFFFFFFFC
MSI_CLSID = uuid.UUID("000c1084-0000-0000-c000-000000000046").bytes_le
SUMMARY_FMTID = uuid.UUID("f29f85e0-4ff9-1068-ab91-08002b27b3d9").bytes_le


class ValidationError(ValueError):
    pass


def require(condition, message):
    if not condition:
        raise ValidationError(message)


def number(data, offset, fmt="I"):
    length = struct.calcsize("<" + fmt)
    require(0 <= offset <= len(data) - length, "Truncated binary structure")
    return struct.unpack_from("<" + fmt, data, offset)[0]


class CompoundFile:
    """Read only the CFB structures needed to locate the summary stream safely."""

    def __init__(self, data):
        self.data = data
        require(len(data) >= 512, "Truncated compound-file header")
        require(data[:8] == bytes.fromhex("d0cf11e0a1b11ae1"), "Invalid CFB signature")
        require(data[8:24] == bytes(16), "CFB header CLSID must be zero")
        self.major = number(data, 26, "H")
        require(self.major in (3, 4), "Unsupported CFB major version")
        require(number(data, 28, "H") == 0xFFFE, "Invalid CFB byte order")
        shift = 9 if self.major == 3 else 12
        require(number(data, 30, "H") == shift, "CFB sector size disagrees with version")
        require(number(data, 32, "H") == 6, "Invalid CFB mini-sector size")
        require(data[34:40] == bytes(6), "CFB reserved header bytes must be zero")
        require(number(data, 56) == 4096, "Invalid CFB mini-stream cutoff")
        self.sector_size = 1 << shift
        require(len(data) % self.sector_size == 0, "Truncated CFB sector")
        require(data[512:self.sector_size] == bytes(self.sector_size - 512),
                "CFB version-4 header padding must be zero")
        self.sector_count = len(data) // self.sector_size - 1
        directory_count = number(data, 40)
        require(self.major != 3 or directory_count == 0,
                "CFB version-3 directory-sector count must be zero")

        fat_count = number(data, 44)
        difat_count = number(data, 72)
        require(0 < fat_count <= self.sector_count and difat_count <= self.sector_count,
                "Invalid FAT/DIFAT sector count")
        fat_ids = [sid for sid in struct.unpack_from("<109I", data, 76) if sid != FREE]
        difat_ids = set()
        next_sid = number(data, 68)
        for _ in range(difat_count):
            require(next_sid not in difat_ids, "DIFAT chain contains a cycle")
            difat_ids.add(next_sid)
            block = self.sector(next_sid)
            ids = struct.unpack("<" + "I" * (self.sector_size // 4), block)
            fat_ids.extend(sid for sid in ids[:-1] if sid != FREE)
            next_sid = ids[-1]
        require(next_sid == END, "Invalid DIFAT chain terminator")
        require(len(fat_ids) == fat_count and len(set(fat_ids)) == fat_count,
                "FAT sector count mismatch or duplicate FAT sector")
        require(not difat_ids.intersection(fat_ids), "FAT and DIFAT sectors overlap")
        fat_bytes = b"".join(self.sector(sid) for sid in fat_ids)
        self.fat = struct.unpack("<" + "I" * (len(fat_bytes) // 4), fat_bytes)
        require(len(self.fat) >= self.sector_count, "FAT does not cover the file")
        require(all(self.fat[sid] == FAT_SECTOR for sid in fat_ids), "Invalid FAT sector marker")
        require(all(self.fat[sid] == DIFAT_SECTOR for sid in difat_ids), "Invalid DIFAT sector marker")

        directory_ids = self.chain(number(data, 48), self.fat, self.sector_count)
        require(self.major != 4 or len(directory_ids) == directory_count,
                "CFB directory-sector count mismatch")
        directory = b"".join(self.sector(sid) for sid in directory_ids)
        self.entries = []
        for offset in range(0, len(directory), 128):
            entry = directory[offset:offset + 128]
            kind = entry[66]
            if kind == 0:
                self.entries.append(None)
                continue
            require(kind in (1, 2, 5), "Invalid directory entry type")
            name_length = number(entry, 64, "H")
            require(2 <= name_length <= 64 and name_length % 2 == 0,
                    "Invalid directory entry name length")
            require(entry[name_length - 2:name_length] == b"\0\0", "Unterminated directory name")
            name = entry[:name_length - 2].decode("utf-16le")
            require("\0" not in name, "Embedded NUL in directory name")
            size = number(entry, 120, "Q")
            require(self.major != 3 or size <= 0xFFFFFFFF, "Invalid version-3 stream size")
            self.entries.append((name, kind, number(entry, 68), number(entry, 72),
                                 number(entry, 76), number(entry, 116), size, entry[80:96]))
        require(self.entries and self.entries[0] is not None, "Missing CFB root entry")
        root = self.entries[0]
        require(root[0] == "Root Entry" and root[1] == 5, "Invalid CFB root directory")
        require(root[7] == MSI_CLSID, "Root storage CLSID is not an MSI installation database")
        self.root = root

    def sector(self, sid):
        require(0 <= sid < self.sector_count, "CFB sector index is outside the file")
        offset = (sid + 1) * self.sector_size
        return self.data[offset:offset + self.sector_size]

    @staticmethod
    def chain(start, table, limit, expected=None):
        result = []
        seen = set()
        while start != END:
            require(0 <= start < min(limit, len(table)), "Invalid CFB chain sector")
            require(start not in seen, "CFB chain contains a cycle")
            require(expected is None or len(result) < expected, "CFB chain exceeds stream size")
            seen.add(start)
            result.append(start)
            start = table[start]
        require(expected is None or len(result) == expected, "CFB chain is shorter than stream size")
        return result

    def regular_stream(self, start, size):
        count = (size + self.sector_size - 1) // self.sector_size
        ids = self.chain(start, self.fat, self.sector_count, count)
        return b"".join(self.sector(sid) for sid in ids)[:size]

    def summary_stream(self):
        # Walk the root's sibling tree; do not accept an unreachable fake stream.
        pending = [self.root[4]]
        seen = set()
        matches = []
        while pending:
            index = pending.pop()
            if index == FREE:
                continue
            require(0 < index < len(self.entries) and index not in seen,
                    "Invalid or cyclic root directory tree")
            seen.add(index)
            entry = self.entries[index]
            require(entry is not None, "Directory tree references an unused entry")
            pending.extend((entry[2], entry[3]))
            if entry[0] == "\x05SummaryInformation":
                matches.append(entry)
        require(len(matches) == 1 and matches[0][1] == 2, "Missing or ambiguous SummaryInformation stream")
        entry = matches[0]
        require(entry[7] == bytes(16), "SummaryInformation stream has a nonzero CLSID")
        size = entry[6]
        if size >= 4096:
            return self.regular_stream(entry[5], size)
        mini_count = number(self.data, 64)
        require(0 < mini_count <= self.sector_count, "Missing or invalid mini FAT")
        mini_fat_bytes = self.regular_stream(number(self.data, 60), mini_count * self.sector_size)
        mini_fat = struct.unpack("<" + "I" * (len(mini_fat_bytes) // 4), mini_fat_bytes)
        mini_stream = self.regular_stream(self.root[5], self.root[6])
        ids = self.chain(entry[5], mini_fat, len(mini_stream) // 64, (size + 63) // 64)
        return b"".join(mini_stream[sid * 64:(sid + 1) * 64] for sid in ids)[:size]


def validate_summary(data):
    data = bytes(data)
    require(len(data) >= 48, "Truncated SummaryInformation header")
    require(data[:2] == b"\xfe\xff", "Invalid summary property-set byte order")
    require(number(data, 24) == 1 and data[28:44] == SUMMARY_FMTID,
            "SummaryInformation must contain its expected property set")
    section = number(data, 44)
    require(section >= 48 and section % 4 == 0, "Invalid summary section offset")
    size = number(data, section)
    count = number(data, section + 4)
    require(8 <= size <= len(data) - section and count <= (size - 8) // 8,
            "Truncated summary section or property table")
    properties = {}
    for index in range(count):
        pid = number(data, section + 8 + index * 8)
        offset = number(data, section + 12 + index * 8)
        require(pid not in properties, "Duplicate summary property ID")
        require(8 + count * 8 <= offset <= size - 4 and offset % 4 == 0,
                "Invalid summary property offset")
        properties[pid] = offset
    offsets = sorted(properties.values())
    require(len(set(offsets)) == count, "Overlapping summary property offsets")
    limits = dict(zip(offsets, offsets[1:] + [size]))
    values = {}
    types = {1: 2, **{pid: 30 for pid in (2, 3, 4, 5, 6, 7, 8, 9, 18)},
             **{pid: 64 for pid in (11, 12, 13)}, **{pid: 3 for pid in (14, 15, 16, 19)}}
    for pid, offset in properties.items():
        limit = section + limits[offset]
        cursor = section + offset
        kind = number(data, cursor)
        if pid not in types:
            continue
        require(kind == types[pid], f"Summary PID {pid} has incorrect VARIANT type {kind}")
        if kind == 2:
            require(cursor + 6 <= limit, "Truncated summary codepage")
            values[pid] = number(data, cursor + 4, "H")
        elif kind == 3:
            require(cursor + 8 <= limit, "Truncated summary integer")
            values[pid] = number(data, cursor + 4, "i")
        elif kind == 64:
            require(cursor + 12 <= limit, "Truncated summary FILETIME")
        else:
            length = number(data, cursor + 4)
            require(0 < length <= limit - cursor - 8, "Truncated summary string")
            raw = data[cursor + 8:cursor + 8 + length]
            require(raw[-1:] == b"\0" and b"\0" not in raw[:-1], "Invalid summary string terminator")
            values[pid] = raw[:-1]
    codepage = values.get(1)
    signed = codepage if codepage is None or codepage < 32768 else codepage - 65536
    require(codepage == 1252,
            f"Release summary codepage must be ANSI 1252; found {codepage} (VT_I2 signed {signed}). "
            "UTF-8 65001 is not the release summary encoding; the database codepage is independent.")
    for pid, value in list(values.items()):
        if isinstance(value, bytes):
            values[pid] = value.decode("cp1252")
    template = values.get(7, "")
    require(re.fullmatch(r"x64;[0-9]+(?:,[0-9]+)*", template) is not None,
            f"Expected an x64 MSI Template with language IDs, found {template!r}")
    package_code = values.get(9, "")
    require(re.fullmatch(r"\{[0-9A-Fa-f]{8}(?:-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}\}", package_code) is not None,
            "Summary Revision Number must be a package-code GUID")
    require(values.get(14, 0) >= 200, "x64 MSI requires a minimum installer version of 200 or later")
    require(isinstance(values.get(15), int) and values[15] >= 0, "Missing or invalid summary Word Count flags")
    require(not values[15] & 8 or values[14] >= 400, "Non-elevated MSI flag requires Installer 4.0 or later")
    return values


def validate_bytes(data):
    return validate_summary(CompoundFile(data).summary_stream())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("msi", type=Path, nargs="+", help="MSI release package(s) to validate")
    args = parser.parse_args()
    failed = False
    for path in args.msi:
        try:
            data = path.read_bytes()
            values = validate_bytes(data)
            print(f"PASS: {path}: summary CP={values[1]}, Template={values[7]}, "
                  f"Installer={values[14]}, SHA256={hashlib.sha256(data).hexdigest()}")
        except (OSError, ValueError, struct.error) as error:
            print(f"FAIL: {path}: {error}", file=sys.stderr)
            failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
