# Feature parity with old superzip 7.23 (build 47832)

This matrix was built by inventorying the shipped old superzip installation, then
implementing each item against that inventory. The evidence trail — which files
and strings established each row — is in [EVIDENCE.md](EVIDENCE.md).

Legend: ✅ implemented · ⚠️ partial or different mechanism · ❌ not implemented

## Archive formats

| Format | old superzip | SuperZip | Notes |
| --- | --- | --- | --- |
| ZIP | ✅ | ✅ | read, create, edit, AES, ZipCrypto, 64-bit, comments |
| ZIPX | ✅ | ✅ | AES-256 with LZMA/BZip2/Deflate64/Zstd members |
| 7Z | ✅ | ✅ | read, create, AES-256, header encryption, split |
| RAR / RAR5 | ✅ | ⚠️ read only | extraction through `unrar`; no free RAR encoder exists |
| TAR | ✅ | ✅ | plus TGZ, TBZ2, TXZ, TZST |
| GZ / BZ2 / XZ / ZST | ✅ | ✅ | single-stream, original file name restored from the header |
| LZH / LHA | ✅ | ⚠️ read only | `delharc` decodes; encoding LZH needs an encoder |
| CAB | ✅ | ⚠️ read only | `cab` crate decodes MSZIP/Quantum/LZX |
| ISO | ✅ | ⚠️ read only | ISO9660 + Joliet; Rock Ridge not parsed |
| ALZ | ✅ | ❌ | proprietary ESTsoft format, no public specification |
| EGG | ✅ | ❌ | proprietary ESTsoft format |
| ZPAQ | ✅ | ❌ | no maintained Rust implementation |
| SFX (EXE) | ✅ | ✅ | ZIP payload + `superzip-sfx.exe` stub, custom title/message/run command |

## Compression and encryption

| Feature | old superzip | SuperZip | Notes |
| --- | --- | --- | --- |
| Compression levels 0–9 | ✅ | ✅ | Store → maximum, per format |
| LZMA / LZMA2 | ✅ | ✅ | 7z and ZIPX |
| Deflate / Deflate64 | ✅ | ✅ | |
| BZip2 | ✅ | ✅ | |
| Zstandard | ✅ | ✅ | |
| PPMd | ✅ | ⚠️ read | `sevenz-rust2` decodes PPMd, encodes LZMA2 by default |
| LZ4 / Brotli | ✅ | ⚠️ | 7z read support; not offered when creating |
| Zopfli | ✅ | ❌ | very slow; documented gap |
| ZipCrypto | ✅ | ✅ | guarded behind `zip::unstable` |
| AES-128 / AES-256 | ✅ | ✅ | WinZip AE-1/AE-2 |
| 7z AES-256 + encrypt names | ✅ | ✅ | |
| Password manager | ✅ | ✅ | Argon2id + AES-256-GCM vault |
| ZIP password recovery | ✅ | ✅ | charset / length / prefix search on a thread pool |

## Archive operations

| Operation | old superzip | SuperZip | Notes |
| --- | --- | --- | --- |
| Create / add / extract / list / test | ✅ | ✅ | |
| Delete entries | ✅ | ✅ | ZIP in place; other formats rebuild |
| Rename entries | ✅ | ✅ | ZIP in place |
| Archive comment | ✅ | ✅ | read + write, shown in the preview pane |
| Split volumes | ✅ | ✅ | `name.z01…zip` and `name.7z.001…` |
| Merge / extract split set | ✅ | ✅ | volumes concatenated by a seekable reader |
| Repair damaged ZIP | ✅ | ✅ | rebuilds local headers + central directory + EOCD |
| Preview without extraction | ✅ | ✅ | text, image, hex, comment |
| Find in archive | ✅ | ✅ | name filter plus quick filter box |
| Drag & drop in and out | ✅ | ✅ | |
| Multi-volume RAR / 7z | ✅ | ✅ | |
| Shell context menu / file associations | ✅ | ❌ | requires a shell extension DLL; out of scope |
| Auto-updater | ✅ | ❌ | out of scope |

## Console tool (`bz.exe` ↔ `sz.exe`)

| Command / switch | old superzip | SuperZip |
| --- | --- | --- |
| `a`, `x`, `t`, `d`, `c`, `e`, `l`, `v`, `rn` | ✅ | ✅ |
| `-l:<0..9>` | ✅ | ✅ |
| `-r` / `-r-` | ✅ | ✅ |
| `-aoa` / `-aos` / `-aou` | ✅ | ✅ |
| `-sfx` | ✅ | ✅ |
| `-p:<password>` | ✅ | ✅ |
| `-o:<dir>` | ✅ | ✅ |
| `-y` | ✅ | ✅ |
| `-fmt:<fmt>` | ✅ | ✅ (plus `tbz`, `txz`, `tzst`, `bz2`, `zst`) |
| `-v:<size>` | ✅ | ✅ |
| `-target:auto` / `-target:name` | ✅ | ✅ |
| `-cp:<codepage>` | ✅ | ✅ |
| `-zopfli` | ✅ | ❌ |

## Interface

| Element | old superzip | SuperZip |
| --- | --- | --- |
| Explorer-style folder tree | ✅ | ✅ |
| Details / small / medium / large / extra large icons (Ctrl+wheel zoom) | ✅ | ✅ |
| Sortable, configurable columns | ✅ | ✅ |
| Light and dark themes | ✅ (7.23) | ✅, plus "follow Windows" |
| Accent colours | ❌ | ✅ 8 accents |
| Compress / extract / test / find dialogs | ✅ | ✅ |
| Password manager UI | ✅ | ✅ |
| Password recovery UI | ✅ | ✅ |
| Settings tabs | ✅ | ✅ 7 tabs |
| 48 interface languages | ✅ | ⚠️ loader + English; drop `*.lang` files into `langs\` |
| Code page selection for legacy ZIPs | ✅ | ✅ 14 entries |
| Malware scan on extract (AMSI) | ✅ | ✅ |
| Recycle Bin deletion of archives | ✅ | ✅ |
| Long paths (> 260 chars) | ✅ | ✅ `\\?\` prefix |
| Auto-expand single-root archives | ✅ | ✅ |
| Portable mode | ✅ `bzconfig.ini` | ✅ `superzip.ini` |

## Deliberate differences

1. **RAR writing** is not implemented. RAR compression is proprietary; every
   third-party library either forbids creation or ships a licensed binary.
2. **ALZ / EGG / ZPAQ** are not supported at all. ALZ and EGG are undocumented
   ESTsoft formats, and there is no maintained ZPAQ implementation.
3. **No shell extension.** Registering context-menu handlers needs a signed
   in-process COM DLL, which is outside the scope of this repository.
4. **Zopfli** is not exposed even though the format is supported; the trade-off
   (minutes of CPU for ~3 % smaller output) did not seem worth the UI space.
5. The UI is a single window with in-app dialogs instead of separate top-level
   windows, so it behaves like a modern tabbed application rather than a
   multi-window tool.
