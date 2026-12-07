"""Build the ISO test images in tests/fixtures/iso/ (gzip-compressed).

Needs pycdlib (pip install pycdlib); run it from a venv outside the repo:

    python -I tools/make-iso-fixtures.py

The images exercise Rock Ridge (long names, POSIX modes, symlinks, deep
directory relocation, continuation areas), Joliet and plain ISO 9660.
"""

import gzip
import io
import os
import sys

import pycdlib

OUT = os.path.join(os.path.dirname(__file__), "..", "tests", "fixtures", "iso")

HELLO = b"hello from rock ridge\n"
BIG = bytes((i * 7 + i // 251) & 0xFF for i in range(70_000))
LONG = "a-really-long-file-name-that-iso9660-level-1-could-never-hold-" + "x" * 120 + ".txt"
UNICODE = "日本語のファイル.txt"


def add(iso, iso_path, data, rr=None, joliet=None, mode=None):
    kw = {}
    if rr is not None:
        kw["rr_name"] = rr
    if joliet is not None:
        kw["joliet_path"] = joliet
    if mode is not None:
        kw["file_mode"] = mode
    iso.add_fp(io.BytesIO(data), len(data), iso_path, **kw)


def build(name, rock_ridge, joliet):
    iso = pycdlib.PyCdlib()
    kw = {"interchange_level": 3, "vol_ident": "SZTEST"}
    if rock_ridge:
        kw["rock_ridge"] = "1.09"
    if joliet:
        kw["joliet"] = 3
    iso.new(**kw)

    rr = rock_ridge
    j = joliet
    add(iso, "/HELLO.TXT;1", HELLO,
        rr="Hello.txt" if rr else None, joliet="/Hello.txt" if j else None,
        mode=0o100644 if rr else None)
    add(iso, "/BIG.BIN;1", BIG,
        rr="big.bin" if rr else None, joliet="/big.bin" if j else None,
        mode=0o100600 if rr else None)
    add(iso, "/SCRIPT.SH;1", b"#!/bin/sh\necho hi\n",
        rr="script.sh" if rr else None, joliet="/script.sh" if j else None,
        mode=0o100755 if rr else None)

    if rr or j:
        add(iso, "/LONG.TXT;1", b"long name\n",
            rr=LONG if rr else None, joliet=("/" + LONG[:64]) if j else None,
            mode=0o100644 if rr else None)
        add(iso, "/UNICODE.TXT;1", UNICODE.encode("utf-8"),
            rr=UNICODE if rr else None, joliet=("/" + UNICODE) if j else None,
            mode=0o100644 if rr else None)

    # Nested folders; with Rock Ridge, depth > 8 forces rr_moved relocation.
    path = ""
    jpath = ""
    depth = 10 if rr else 4
    for level in range(1, depth + 1):
        path += f"/D{level}"
        jpath += f"/Dir{level}"
        kw = {}
        if rr:
            kw["rr_name"] = f"dir{level}"
        if j:
            kw["joliet_path"] = jpath
        iso.add_directory(path, **kw)
    add(iso, path + "/DEEP.TXT;1", b"deep file\n",
        rr="deep.txt" if rr else None, joliet=(jpath + "/deep.txt") if j else None,
        mode=0o100444 if rr else None)

    if rr:
        iso.add_symlink("/LINK.;1", rr_symlink_name="link-to-hello", rr_path="Hello.txt")
        iso.add_symlink("/ABS.;1", rr_symlink_name="abs-link", rr_path="/usr/share/../lib/x")

    raw = io.BytesIO()
    iso.write_fp(raw)
    iso.close()
    os.makedirs(OUT, exist_ok=True)
    with gzip.GzipFile(os.path.join(OUT, name + ".iso.gz"), "wb", mtime=0) as f:
        f.write(raw.getvalue())
    print(name, len(raw.getvalue()))


def main():
    build("rockridge_joliet", rock_ridge=True, joliet=True)
    build("rockridge", rock_ridge=True, joliet=False)
    build("joliet", rock_ridge=False, joliet=True)
    build("plain", rock_ridge=False, joliet=False)


if __name__ == "__main__":
    sys.exit(main())
