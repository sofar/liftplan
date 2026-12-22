#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Check that liftplan.exe is fit to ship.

It must be a GUI program. A console program opens a black terminal window
next to the app every time it starts.

It must not need the Visual C++ runtime DLLs (VCRUNTIME140.dll and friends).
A Windows PC without that runtime installed can't start the program.

The release workflow runs this after building. It reads the .exe file itself,
so it works on any system.

Usage: python3 dist/check-windows-exe.py target/release/liftplan.exe
"""

import struct
import sys

GUI = 2
CONSOLE = 3

# DLLs that come with the Visual C++ runtime. Windows doesn't always have them.
# The api-ms-win-crt-* DLLs belong to the Universal C Runtime, which is part of
# Windows 10 and later, so those are fine.
RUNTIME_DLLS = ("vcruntime", "msvcp", "concrt", "vccorlib")


def read_exe(path):
    """Return the subsystem number and the names of all imported DLLs."""
    data = open(path, "rb").read()
    if data[:2] != b"MZ":
        sys.exit(f"{path}: not a Windows program")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        sys.exit(f"{path}: no PE header")
    sections_count = struct.unpack_from("<H", data, pe + 6)[0]
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    opt = pe + 24
    magic = struct.unpack_from("<H", data, opt)[0]
    # The data directories start later in 64-bit programs (PE32+).
    dirs = opt + (112 if magic == 0x20B else 96)
    subsystem = struct.unpack_from("<H", data, opt + 68)[0]

    sections = []
    table = opt + optional_size
    for i in range(sections_count):
        size, addr, raw_size, raw_at = struct.unpack_from("<IIII", data, table + i * 40 + 8)
        sections.append((addr, max(size, raw_size), raw_at))

    def at(rva):
        """File offset of a memory address in the program."""
        for addr, size, raw_at in sections:
            if addr <= rva < addr + size:
                return rva - addr + raw_at
        raise ValueError(f"address {rva:#x} is in no section")

    def name(rva):
        start = at(rva)
        return data[start:data.index(b"\0", start)].decode("ascii", "replace")

    dlls = []
    # Normal imports (data directory 1). Each entry is 20 bytes, and the DLL
    # name's address is at byte 12. An all-zero entry ends the list.
    rva = struct.unpack_from("<I", data, dirs + 1 * 8)[0]
    if rva:
        entry = at(rva)
        while data[entry:entry + 20] != bytes(20):
            dlls.append(name(struct.unpack_from("<I", data, entry + 12)[0]))
            entry += 20
    # Delay-loaded imports (data directory 13). Each entry is 32 bytes, and
    # the DLL name's address is at byte 4.
    rva = struct.unpack_from("<I", data, dirs + 13 * 8)[0]
    if rva:
        entry = at(rva)
        while data[entry:entry + 32] != bytes(32):
            dlls.append(name(struct.unpack_from("<I", data, entry + 4)[0]))
            entry += 32
    return subsystem, dlls


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__.strip().splitlines()[-1])
    path = sys.argv[1]
    subsystem, dlls = read_exe(path)
    problems = []
    if subsystem != GUI:
        kind = "a console program" if subsystem == CONSOLE else f"subsystem {subsystem}"
        problems.append(f"it is {kind}, so it opens a console window next to the app")
    runtime = sorted({d for d in dlls if d.lower().startswith(RUNTIME_DLLS)})
    if runtime:
        problems.append(f"it needs the Visual C++ runtime: {', '.join(runtime)}")
    print(f"{path}: {len(dlls)} DLLs imported")
    if problems:
        for p in problems:
            print(f"FAIL: {p}")
        sys.exit(1)
    print("OK: GUI program, no Visual C++ runtime needed")


if __name__ == "__main__":
    main()
