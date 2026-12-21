#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Write dist/THIRD-PARTY-LICENSES.txt. The file lists the license of every
outside package built into the Liftplan program.

The script starts at the liftplan crate and follows its normal dependencies
for every target platform. Build tools and test-only packages are left out.
For each package it copies the license files from the package's source
folder. A license text that many packages share is printed only once, with
the list of packages it covers.

Two packages need extra care. egui builds some fonts into the program, and
their licenses live in epaint_default_fonts/fonts/*.txt. Lua's own license
sits at the end of lua.h in lua-src. lua-src is a build tool, but the Lua
code it compiles ends up in the program.

Usage: python3 dist/third-party-licenses.py   (run it from the repository root)
"""

import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "dist" / "THIRD-PARTY-LICENSES.txt"
LICENSE_NAME = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)", re.IGNORECASE)


def metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


def shipped_packages(meta):
    """Return the ids of all packages the root needs at run time."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        pid = todo.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    seen.discard(root)
    return seen


def lua_license(pkg_dir):
    """Return the Lua copyright notice from the newest lua.h in lua-src."""
    headers = sorted(pkg_dir.glob("lua-5.4*/lua.h"))
    if not headers:
        return None
    text = headers[-1].read_text(errors="replace")
    m = re.search(r"/\*{10,}\n(\* Copyright.*?)\*{10,}\*/", text, re.S)
    if not m:
        return None
    return "\n".join(line.lstrip("* ").rstrip() for line in m.group(1).splitlines()).strip()


def license_texts(pkg):
    pkg_dir = Path(pkg["manifest_path"]).parent
    files = sorted(p for p in pkg_dir.iterdir() if p.is_file() and LICENSE_NAME.match(p.name))
    if pkg["name"] == "epaint_default_fonts":
        files += sorted((pkg_dir / "fonts").glob("*.txt"))
    return [(f.name, f.read_text(errors="replace").strip()) for f in files]


def main():
    meta = metadata()
    by_id = {p["id"]: p for p in meta["packages"]}
    pkgs = sorted((by_id[i] for i in shipped_packages(meta)),
                  key=lambda p: (p["name"], p["version"]))

    covers = defaultdict(list)     # license text -> ["name version (file)"]
    missing = []

    # mlua builds Lua from lua-src. lua-src is a build tool, so the walk above
    # skips it. The Lua code it builds still ends up in the program.
    if any(p["name"] == "mlua-sys" for p in pkgs):
        for p in meta["packages"]:
            if p["name"] == "lua-src":
                lua = lua_license(Path(p["manifest_path"]).parent)
                if lua:
                    covers[lua].append(f'Lua 5.4 (via lua-src {p["version"]}, lua.h)')
    for p in pkgs:
        label = f'{p["name"]} {p["version"]}'
        texts = license_texts(p)
        if not texts:
            missing.append(f'{label}: {p.get("license") or "no license field"}')
        for fname, text in texts:
            covers[text].append(f"{label} ({fname})")

    lines = [
        "Third-party software in Liftplan",
        "================================",
        "",
        "Liftplan uses the GNU General Public License, version 3 or later (see",
        "LICENSE). The program also contains the outside software listed here.",
        "The license for each part is copied below.",
        "",
        "Packages:",
        "",
    ]
    lines += [f'  {p["name"]} {p["version"]}  ({p.get("license") or "?"})' for p in pkgs]
    if missing:
        lines += ["", "These packages come without a license file. The license named in each",
                  "package's metadata is shown. The full text of each license is below.", ""]
        lines += [f"  {m}" for m in missing]
    for text, users in sorted(covers.items(), key=lambda kv: kv[1][0]):
        lines += ["", "", "-" * 78, "Applies to:"]
        lines += [f"  {u}" for u in users]
        lines += ["-" * 78, "", text]
    OUT.write_text("\n".join(lines) + "\n")
    print(f"wrote {OUT}: {len(pkgs)} packages, {len(covers)} distinct texts, "
          f"{len(missing)} without a license file", file=sys.stderr)


if __name__ == "__main__":
    main()
