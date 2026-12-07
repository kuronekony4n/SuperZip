"""Write the small ALZ and EGG archives used by tests/alz_egg_read.rs.

No free tool creates ALZ or EGG files, so these are put together byte by byte
from the format descriptions (unalz for ALZ, ESTsoft's EGG Format
Specification 1.0 for EGG). They only exercise SuperZip's reader; nothing here
is meant to be a general purpose ALZ/EGG writer.

Run from the repository root:

    python -I tools/make_alz_egg_fixtures.py

The output is deterministic (fixed times, salts and padding).
"""

import bz2
import hashlib
import hmac
import lzma
import os
import struct
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ALZ_DIR = os.path.join(ROOT, "tests", "fixtures", "alz")
EGG_DIR = os.path.join(ROOT, "tests", "fixtures", "egg")

# 2024-05-06 07:08:10 local time, MS-DOS format (date << 16 | time).
DOS_TIME = (((2024 - 1980) << 9 | 5 << 5 | 6) << 16) | (7 << 11 | 8 << 5 | 10 // 2)
# 2024-05-06 07:08:10 UTC as a Windows FILETIME and as Unix seconds.
UNIX_TIME = 1714979290
FILETIME = (UNIX_TIME + 11644473600) * 10_000_000


def crc32(data):
    return zlib.crc32(data) & 0xFFFFFFFF


def raw_deflate(data):
    c = zlib.compressobj(9, zlib.DEFLATED, -15)
    return c.compress(data) + c.flush()


def text(n, seed):
    words = ["alpha", "beta", "gamma", "delta", "ALZip", "EGG", "archive", "test",
             "압축", "파일"]
    out = []
    i = seed
    while sum(len(w) + 1 for w in out) < n:
        i = (i * 1103515245 + 12345) & 0x7FFFFFFF
        out.append(words[(i >> 8) % len(words)])
    return (" ".join(out)).encode("utf-8")[:n]


def binary(n, seed):
    out = bytearray()
    x = seed
    while len(out) < n:
        x = (x * 6364136223846793005 + 1442695040888963407) & 0xFFFFFFFFFFFFFFFF
        out += struct.pack("<Q", x)
    return bytes(out[:n])


# ---------------------------------------------------------------------------
# PKWARE traditional encryption
# ---------------------------------------------------------------------------

CRC_TABLE = []
for _i in range(256):
    _c = _i
    for _ in range(8):
        _c = (0xEDB88320 ^ (_c >> 1)) if _c & 1 else (_c >> 1)
    CRC_TABLE.append(_c)


class ZipCrypto:
    def __init__(self, password):
        self.k = [0x12345678, 0x23456789, 0x34567890]
        for b in password:
            self.update(b)

    def update(self, b):
        k = self.k
        k[0] = CRC_TABLE[(k[0] ^ b) & 0xFF] ^ (k[0] >> 8)
        k[1] = ((k[1] + (k[0] & 0xFF)) * 134775813 + 1) & 0xFFFFFFFF
        k[2] = CRC_TABLE[(k[2] ^ (k[1] >> 24)) & 0xFF] ^ (k[2] >> 8)

    def encrypt(self, data):
        out = bytearray()
        for p in data:
            t = (self.k[2] | 2) & 0xFFFF
            out.append(p ^ (((t * (t ^ 1)) >> 8) & 0xFF))
            self.update(p)
        return bytes(out)


def zipcrypto_header(keys, check_byte, seed):
    return keys.encrypt(binary(11, seed) + bytes([check_byte]))


# ---------------------------------------------------------------------------
# AES (encryption direction only, for CTR mode)
# ---------------------------------------------------------------------------

def _xtime(a):
    a <<= 1
    return (a ^ 0x11B) if a & 0x100 else a


def _make_sbox():
    sbox = [0] * 256
    p = q = 1
    while True:
        p = p ^ _xtime(p)  # multiply by 3
        q ^= q << 1
        q ^= q << 2
        q ^= q << 4
        q &= 0xFF
        if q & 0x80:
            q ^= 0x09
        x = q ^ ((q << 1) | (q >> 7)) ^ ((q << 2) | (q >> 6)) ^ ((q << 3) | (q >> 5)) ^ ((q << 4) | (q >> 4))
        sbox[p] = (x ^ 0x63) & 0xFF
        if p == 1:
            break
    sbox[0] = 0x63
    return sbox


SBOX = _make_sbox()


class Aes:
    def __init__(self, key):
        nk = len(key) // 4
        self.rounds = nk + 6
        w = [list(key[4 * i:4 * i + 4]) for i in range(nk)]
        rcon = 1
        for i in range(nk, 4 * (self.rounds + 1)):
            t = list(w[i - 1])
            if i % nk == 0:
                t = [SBOX[b] for b in t[1:] + t[:1]]
                t[0] ^= rcon
                rcon = _xtime(rcon) & 0xFF
            elif nk > 6 and i % nk == 4:
                t = [SBOX[b] for b in t]
            w.append([a ^ b for a, b in zip(w[i - nk], t)])
        self.w = w

    def encrypt_block(self, block):
        s = [b ^ k for b, k in zip(block, sum(self.w[0:4], []))]
        for r in range(1, self.rounds + 1):
            s = [SBOX[b] for b in s]
            # ShiftRows (state is column major)
            s = [s[(i + 4 * (i % 4)) % 16] for i in range(16)]
            if r != self.rounds:
                t = []
                for c in range(4):
                    a = s[4 * c:4 * c + 4]
                    x = a[0] ^ a[1] ^ a[2] ^ a[3]
                    t += [a[i] ^ x ^ (_xtime(a[i] ^ a[(i + 1) % 4]) & 0xFF) for i in range(4)]
                s = t
            s = [b ^ k for b, k in zip(s, sum(self.w[4 * r:4 * r + 4], []))]
        return bytes(s)


# FIPS-197 appendix C checks.
assert Aes(bytes(range(16))).encrypt_block(bytes.fromhex("00112233445566778899aabbccddeeff")).hex() \
    == "69c4e0d86a7b0430d8cdb78070b4c55a"
assert Aes(bytes(range(32))).encrypt_block(bytes.fromhex("00112233445566778899aabbccddeeff")).hex() \
    == "8ea2b7ca516745bfeafc49904b496089"


def winzip_aes_encrypt(password, salt, data):
    """WinZip AE: returns (verifier, ciphertext, 10 byte HMAC)."""
    key_len = len(salt) * 2
    k = hashlib.pbkdf2_hmac("sha1", password, salt, 1000, 2 * key_len + 2)
    aes = Aes(k[:key_len])
    out = bytearray()
    counter = 0
    for i in range(0, len(data), 16):
        counter += 1
        ks = aes.encrypt_block(struct.pack("<QQ", counter, 0))
        out += bytes(a ^ b for a, b in zip(data[i:i + 16], ks))
    mac = hmac.new(k[key_len:2 * key_len], bytes(out), "sha1").digest()[:10]
    return k[2 * key_len:], bytes(out), mac


# ---------------------------------------------------------------------------
# ALZ
# ---------------------------------------------------------------------------

def bits_of(data):
    return "".join(format(b, "08b") for b in data)


def alz_bzip2(data):
    """Turn a one block bzip2 stream into ALZip's variant (see alz_bzip2.rs)."""
    std = bz2.compress(data, 9)
    assert std[:4] == b"BZh9"
    bits = bits_of(std[4:])
    assert bits[:48] == format(0x314159265359, "048b")
    body_start = 48 + 32 + 1  # block magic, block CRC, randomised bit
    eos = format(0x177245385090, "048b")
    end = None
    for pad in range(8):
        at = len(bits) - pad - 80
        if bits[at:at + 48] == eos:
            end = at
            break
    assert end is not None, "could not find the bzip2 end marker"
    second = bits.find(format(0x314159265359, "048b"), 48)
    assert second == -1 or second >= end, "data must fit in one bzip2 block"
    out = bits_of(b"DLZ\x01") + bits[body_start:end] + bits_of(b"DLZ\x02")
    out += "0" * (-len(out) % 8)
    return bytes(int(out[i:i + 8], 2) for i in range(0, len(out), 8))


def alz_entry(name, data=None, method=0, attr=0x20, password=None, data_descriptor=False,
              seed=1):
    """One BLZ\\x01 block. `data=None` writes a header without sizes."""
    raw_name = name.encode("cp949") if isinstance(name, str) else name
    flags = 0
    if data is None:
        return (b"BLZ\x01" + struct.pack("<HBIBB", len(raw_name), attr, DOS_TIME, flags, 0)
                + raw_name)
    if method == 0:
        packed = data
    elif method == 1:
        packed = alz_bzip2(data)
    elif method == 2:
        packed = raw_deflate(data)
    else:
        packed = data  # deliberately bogus
    crc = crc32(data)
    enc = b""
    if password is not None:
        flags |= 0x01
        if data_descriptor:
            flags |= 0x08
        keys = ZipCrypto(password)
        check = (DOS_TIME >> 8) & 0xFF if data_descriptor else crc >> 24
        enc = zipcrypto_header(keys, check, seed)
        packed = keys.encrypt(packed)
    width = 1
    while max(len(packed), len(data)) >= 1 << (8 * width):
        width *= 2
    flags |= {1: 0x10, 2: 0x20, 4: 0x40, 8: 0x80}[width]
    fmt = {1: "B", 2: "H", 4: "I", 8: "Q"}[width]
    head = b"BLZ\x01" + struct.pack("<HBIBB", len(raw_name), attr, DOS_TIME, flags, 0)
    head += struct.pack("<BBI", method, 0, crc)
    head += struct.pack("<" + fmt + fmt, len(packed), len(data))
    return head + raw_name + enc + packed


def alz_archive(entries):
    return (b"ALZ\x01" + struct.pack("<HH", 10, 0) + b"".join(entries)
            + b"CLZ\x01" + bytes(12) + b"CLZ\x02")


def alz_split(blob, size):
    """Cut a finished archive into .alz/.a00/... volumes of `size` bytes."""
    vols = []
    pos = 0
    payload = size - 16  # first volume: no head, a 16 byte trailer
    index = 0
    while True:
        chunk = blob[pos:pos + payload]
        pos += len(chunk)
        last = pos >= len(blob)
        head = b"" if index == 0 else b"ALZ\x01" + struct.pack("<HH", 10, index)
        tail = b"" if last else b"CLZ\x01" + bytes(8) + b"CLZ\x03"
        vols.append(head + chunk + tail)
        if last:
            return vols
        index += 1
        payload = size - 8 - 16


# ---------------------------------------------------------------------------
# EGG
# ---------------------------------------------------------------------------

END = struct.pack("<I", 0x08E28222)


def field(magic, data, flags=0):
    return struct.pack("<IBH", magic, flags, len(data)) + data


def egg_header(header_id, extras=b""):
    return b"EGGA" + struct.pack("<HII", 0x0100, header_id, 0) + extras + END


def name_field(name, locale=None):
    raw = name.encode("utf-8") if locale is None else name.encode({949: "cp949", 932: "cp932"}[locale])
    if locale is None:
        return field(0x0A8591AC, raw)
    return struct.pack("<IBHH", 0x0A8591AC, 0x08, len(raw), locale) + raw


def comment_field(text):
    return field(0x04C63672, text.encode("utf-8"))


def windows_field(attr):
    return field(0x2C86950B, struct.pack("<QB", FILETIME, attr))


def posix_field(mode):
    return field(0x1EE922E5, struct.pack("<IIIQ", mode, 1000, 1000, UNIX_TIME))


def compress(method, data):
    if method == 0:
        return data
    if method == 1:
        return raw_deflate(data)
    if method == 2:
        return bz2.compress(data, 9)
    if method == 4:
        filters = [{"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16, "lc": 3, "lp": 0, "pb": 2}]
        props = bytes([(2 * 5 + 0) * 9 + 3]) + struct.pack("<I", 1 << 16)
        return b"\x04\x41\x05\x00" + props + lzma.compress(data, format=lzma.FORMAT_RAW, filters=filters)
    return binary(len(data) // 2 + 7, 99)  # "AZO": data we cannot unpack anyway


def block(method, data, packed=None):
    if packed is None:
        packed = compress(method, data)
    return (struct.pack("<IBBIII", 0x02B50C13, method, 0, len(data), len(packed), crc32(data))
            + END + packed)


def egg_file(file_id, name, data, method=1, extras=None, blocks=None, is_dir=False):
    """A file header plus its blocks. `blocks` overrides the default single block."""
    if extras is None:
        extras = windows_field(0x80 if is_dir else 0x20)
    out = struct.pack("<IIQ", 0x0A8590E3, file_id, len(data)) + name_field(name) + extras + END
    if blocks is not None:
        return out + blocks
    if data:
        out += block(method, data)
    return out


def egg_encrypted_file(file_id, name, data, method, kind, password, seed):
    """kind: 'zip', 'aes128' or 'aes256'."""
    packed = compress(method, data)
    crc = crc32(data)
    if kind == "zip":
        keys = ZipCrypto(password)
        header = zipcrypto_header(keys, crc >> 24, seed)
        packed = keys.encrypt(packed)
        enc = field(0x08D1470F, b"\x00" + header + struct.pack("<I", crc))
    else:
        salt = binary(8 if kind == "aes128" else 16, seed)
        verifier, packed, mac = winzip_aes_encrypt(password, salt, packed)
        enc = field(0x08D1470F, bytes([1 if kind == "aes128" else 2]) + salt + verifier + mac)
    extras = windows_field(0x20) + enc
    return egg_file(file_id, name, data, extras=extras, blocks=block(method, data, packed))


# ---------------------------------------------------------------------------
# Fixture contents
# ---------------------------------------------------------------------------

README = b"Hello from a hand-built archive!\r\n"
DEFLATE_TXT = text(5000, 1)
BZIP2_TXT = text(3000, 2)
LZMA_TXT = text(4000, 3)
KOREAN_TXT = "안녕하세요, ALZ/EGG!\n".encode("utf-8")
BIN = binary(1024, 4)
BIG = text(20000, 5)


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def make_alz():
    write(os.path.join(ALZ_DIR, "basic.alz"), alz_archive([
        alz_entry("readme.txt", README, method=0),
        alz_entry("docs", None, attr=0x10),
        alz_entry("docs\\deflate.txt", DEFLATE_TXT, method=2),
        alz_entry("docs\\bzip2.txt", BZIP2_TXT, method=1),
        alz_entry("empty.txt", None),
        alz_entry("한글파일.txt", KOREAN_TXT, method=2),
    ]))
    pw = b"alz-secret"
    write(os.path.join(ALZ_DIR, "zipcrypto.alz"), alz_archive([
        alz_entry("secret.txt", DEFLATE_TXT, method=2, password=pw, seed=11),
        alz_entry("data.bin", BIN, method=0, password=pw, seed=12),
        alz_entry("descriptor.txt", README, method=2, password=pw, data_descriptor=True, seed=13),
    ]))
    blob = alz_archive([
        alz_entry("part2.txt", DEFLATE_TXT, method=2),
        alz_entry("part1.txt", BIG[:3000], method=0),
    ])
    for i, vol in enumerate(alz_split(blob, 1024)):
        ext = "alz" if i == 0 else "a%02d" % (i - 1)
        write(os.path.join(ALZ_DIR, "split." + ext), vol)
    write(os.path.join(ALZ_DIR, "method3.alz"), alz_archive([
        alz_entry("ok.txt", README, method=0),
        alz_entry("obfuscated.txt", README, method=3),
    ]))


def make_egg():
    # Plain archive: every method, folders, empty file, comments, UTF-8 names.
    big_half = len(BIG) // 2
    multi = block(1, BIG[:big_half]) + block(0, BIG[big_half:])
    files = [
        egg_file(0, "readme.txt", README, method=0,
                 extras=windows_field(0x21) + comment_field("first file")),
        egg_file(1, "docs", b"", is_dir=True),
        egg_file(2, "docs/deflate.txt", DEFLATE_TXT, method=1),
        egg_file(3, "docs/bzip2.txt", BZIP2_TXT, method=2),
        egg_file(4, "docs/lzma.txt", LZMA_TXT, method=4),
        egg_file(5, "empty.txt", b""),
        egg_file(6, "한국어/파일.txt", KOREAN_TXT, method=1),
        egg_file(7, "unix.sh", b"#!/bin/sh\necho hi\n", method=0, extras=posix_field(0o100755)),
        egg_file(8, "multi.txt", BIG, blocks=multi),
    ]
    write(os.path.join(EGG_DIR, "basic.egg"),
          egg_header(0x1111) + b"".join(files) + comment_field("EGG fixture comment") + END)

    # Encryption.
    pw = b"egg-secret"
    zip_multi_keys = ZipCrypto(pw)
    head = zipcrypto_header(zip_multi_keys, crc32(BIG) >> 24, 25)
    p1 = zip_multi_keys.encrypt(raw_deflate(BIG[:big_half]))
    p2 = zip_multi_keys.encrypt(raw_deflate(BIG[big_half:]))
    zip_multi = egg_file(
        4, "zip_multi.txt", BIG,
        extras=windows_field(0x20) + field(0x08D1470F, b"\x00" + head + struct.pack("<I", crc32(BIG))),
        blocks=block(1, BIG[:big_half], p1) + block(1, BIG[big_half:], p2))
    write(os.path.join(EGG_DIR, "encrypted.egg"), egg_header(0x2222) + b"".join([
        egg_encrypted_file(0, "aes256.txt", DEFLATE_TXT, 1, "aes256", pw, 21),
        egg_encrypted_file(1, "aes128.bin", BIN, 0, "aes128", pw, 22),
        egg_encrypted_file(2, "zipcrypto.txt", BZIP2_TXT, 1, "zip", pw, 23),
        egg_file(3, "plain.txt", README, method=0),
        zip_multi,
    ]) + END)

    # Solid: headers first, then one stream cut into two independent blocks
    # (the cut falls inside the second file).
    solid_files = [("a.txt", DEFLATE_TXT), ("sub", None), ("sub/b.txt", BZIP2_TXT),
                   ("sub/empty.txt", b""), ("c.bin", BIN)]
    stream = b"".join(d for _, d in solid_files if d)
    cut = len(DEFLATE_TXT) + 1000
    headers = []
    for i, (name, data) in enumerate(solid_files):
        is_dir = data is None
        data = data or b""
        headers.append(struct.pack("<IIQ", 0x0A8590E3, i, len(data)) + name_field(name)
                       + windows_field(0x80 if is_dir else 0x20) + END)
    write(os.path.join(EGG_DIR, "solid.egg"),
          egg_header(0x3333, field(0x24E5A060, b"")) + b"".join(headers)
          + block(1, stream[:cut]) + block(1, stream[cut:]) + END)

    # AZO: listed, but its data cannot be unpacked.
    write(os.path.join(EGG_DIR, "azo.egg"), egg_header(0x4444) + b"".join([
        egg_file(0, "ok.txt", README, method=0),
        egg_file(1, "packed.azo", DEFLATE_TXT, method=3),
        egg_file(2, "after.txt", BZIP2_TXT, method=1),
    ]) + END)

    # Split into three volumes; the cuts fall inside block data.
    ids = [0x5551, 0x5552, 0x5553]
    body = b"".join([
        egg_file(0, "big.txt", BIG[:6000], method=0),
        egg_file(1, "small.txt", DEFLATE_TXT, method=1),
    ]) + END
    cuts = [2500, 5000]
    parts = [body[:cuts[0]], body[cuts[0]:cuts[1]], body[cuts[1]:]]
    for i, part in enumerate(parts):
        prev_id = ids[i - 1] if i > 0 else 0
        next_id = ids[i + 1] if i + 1 < len(ids) else 0
        head = egg_header(ids[i], field(0x24F5A262, struct.pack("<II", prev_id, next_id)))
        write(os.path.join(EGG_DIR, "split.vol%d.egg" % (i + 1)), head + part)

    # Legacy code page name (CP949), as ALZip writes without UTF-8.
    write(os.path.join(EGG_DIR, "cp949_name.egg"), egg_header(0x6666)
          + struct.pack("<IIQ", 0x0A8590E3, 0, len(README))
          + name_field("한글.txt", locale=949) + windows_field(0x20) + END
          + block(0, README) + END)


if __name__ == "__main__":
    make_alz()
    make_egg()
    print("fixtures written to", ALZ_DIR, "and", EGG_DIR)
