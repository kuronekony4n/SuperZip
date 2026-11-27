# SuperZip

A native Windows archiver written in Rust — a drop-in alternative to old superzip with
the same file-format coverage, the same console-style workflow, and a modern
light/dark interface.

* **GUI**: `superzip.exe` (egui/eframe, no runtime dependencies, single window)
* **CLI**: `sz.exe` — command-compatible with old superzip's `bz.exe`
* **SFX stub**: `superzip-sfx.exe` — used to build self-extracting archives

![SuperZip, dark theme](docs/img/main-dark.png)

| Light | Extract |
| --- | --- |
| ![Light theme](docs/img/main-light.png) | ![Extract dialog](docs/img/extract.png) |

| New archive | Settings | Encrypted archives |
| --- | --- | --- |
| ![New archive](docs/img/new-archive.png) | ![Settings](docs/img/settings.png) | ![AES-256 archive](docs/img/password-prompt.png) |

---

## Highlights

* **Formats** — read: ZIP/ZIPX, 7z, RAR4/RAR5, TAR (+ gz/bz2/xz/zstd variants),
  GZ, BZ2, XZ, ZST, LZH, CAB, ISO. Write: ZIP, ZIPX, 7z, TAR, TGZ, TBZ2, TXZ,
  TZST, GZ, BZ2, XZ, ZST and SFX.
* **Encryption** — AES-256 and AES-128 (WinZip format), legacy ZipCrypto, and
  7z AES-256 including header encryption, so file *names* stay hidden.
* **Split volumes** — ZIP style (`name.z01 … name.zip`) and 7z style
  (`name.7z.001 …`). Volumes are read as one stream.
* **Edit without repacking** — add, delete and rename entries inside a ZIP
  (raw copy, so untouched data is never re-compressed), rewrite the archive
  comment, or repair a damaged ZIP by rebuilding the central directory from
  the local headers.
* **Password manager** — Argon2id + AES-256-GCM vault (`vault.dat`), plus a
  ZIP password recovery dialog that runs a keyspace search in parallel.
* **Preview** — text, images, hex, and archive comments, without extracting.
* **Everything else you expect** — drag & drop, recent files, explorer-style
  folder tree, find, test, sortable columns, 14 file-name code pages, drop-in
  old superzip `.lang` files, and AMSI malware scanning before extraction.

## Requirements

Windows 10 or 11 (x64). Nothing else: the binaries are statically linked apart
from the system DLLs.

## Install

```powershell
# Build once (needs the Rust toolchain pinned by rust-toolchain.toml)
.\build.ps1 -Release

# Copy the three binaries somewhere on PATH and register file types
.\build.ps1 -Install
```

`build.ps1 -Install` copies `superzip.exe`, `sz.exe` and `superzip-sfx.exe` to
`%LOCALAPPDATA%\Programs\SuperZip`, adds that folder to the user `PATH`, and
associates the supported extensions so the "Open with" menu points at SuperZip.

## Command line

`sz.exe` accepts the same commands and switches as old superzip's `bz.exe`:

```
sz <command> [<switches>...] <archive> [<files>...] [<path_to_extract>]

Commands
  a   Add files to archive
  x   eXtract with full path
  t   Test integrity
  d   Delete files from archive
  c   Create new archive (overwrites)
  e   Extract without directory names
  l   List contents
  v   Verbosely list contents
  rn  Rename a file inside the archive

Switches
  -l:<0..9>      Compression level (0 = store, 5 = default, 9 = maximal)
  -r / -r-       Recurse subdirectories
  -aoa -aos -aou Overwrite all / skip / auto-rename
  -sfx           Create a self-extracting .exe
  -p:<password>  Set password
  -o:<dir>       Target folder
  -y             Assume yes for all prompts
  -fmt:<fmt>     zip, zipx, exe, tar, tgz, tbz, txz, 7z, gz, bz2, xz, zst, lzh
  -v:<size>      Volume size (500k, 100MB, …)
  -target:auto   Extract to the target path
  -target:name   Extract into an "archive-name" folder
  -cp:<codepage> File-name code page for legacy ZIPs
  -e             (with x) extract without directory names
```

Examples:

```powershell
sz c -l:9 -p:secret photos.zip .\photos
sz c -fmt:7z -v:100MB backup.7z .\projects
sz x backup.7z.001 -o:D:\restore -aoa
sz t -p:secret photos.zip
sz rn photos.zip "old/name.jpg" "new/name.jpg"
```

## Feature parity with old superzip

The full matrix — including the few deliberate gaps — is in
[docs/FEATURE-PARITY.md](docs/FEATURE-PARITY.md). Short version:

| Area | Status |
| --- | --- |
| ZIP / ZIPX / 7z / TAR / GZ / BZ2 / XZ / ZST / LZH create + extract | ✅ |
| RAR4 / RAR5 read + extract | ✅ (read-only; RAR has no free encoder) |
| CAB / ISO read | ✅ |
| AES-128/256, ZipCrypto, 7z AES + header encryption | ✅ |
| Split volumes, SFX, archive comments, repair, password recovery | ✅ |
| `bz.exe`-compatible console tool | ✅ |
| 48 `.lang` files, 14 code pages | ✅ |
| ALZ / EGG / ZPAQ, shell extension, updater, Zopfli | ❌ see the matrix |

## Layout

```
src/
  engine/        archive backends (zip, 7z, tar, stream, rar, cab, lzh, iso)
                 plus volume concatenation, repair, password recovery
  ui/            the egui interface: main window, dialogs, settings, icons
  app.rs         application state and command handling
  model.rs       entries, folder tree, sorting, formatting helpers
  settings.rs    persisted settings (portable superzip.ini or %APPDATA%)
  theme.rs       palettes, typography, fonts
  platform.rs    Windows integration: system theme, title bar, Recycle Bin
  bin/           superzip (GUI), sz (CLI), superzip-sfx (SFX stub)
```

The archive engine is metadata-first: opening a file only parses headers, and
each operation re-opens the file with a fresh reader, which keeps memory flat on
multi-gigabyte archives while the UI stays responsive — work runs on a worker
thread that reports progress through atomics.

## Notes

* Settings live in `%APPDATA%\SuperZip\settings.json`; drop a `superzip.ini` next
  to the executable to switch to portable mode.
* Password-manager vaults use Argon2id (64 MiB, 3 passes) and AES-256-GCM.
* Extraction refuses `..` components, drive letters, Windows device names and
  reserved characters, and uses `\\?\` paths for names longer than 260 characters.
* RAR creation is intentionally not implemented: the only free encoders are
  proprietary and licence-encumbered.
