![SuperZip: a fast, native archive manager for Windows, written in Rust. A zipper opens to let files out.](docs/img/hero.png)

# SuperZip

A fast, native archive manager for Windows, written in Rust. One small
download gives you a modern light/dark archiver, an Explorer context menu,
and a scriptable command-line tool.

* **GUI**: `superzip.exe` (egui/eframe, single window, no runtime dependencies)
* **CLI**: `sz.exe` (single-letter commands with `-switch:value` options)
* **SFX stub**: `superzip-sfx.exe`, used to build self-extracting archives
* **Installer**: `SuperZip-Setup-<version>.exe`, a per-user setup (no admin rights)

![SuperZip in the dark theme, previewing a Markdown file inside a ZIP](docs/img/main-dark.png)

![Extra large icons with image thumbnails, light theme](docs/img/grid-light.png)

---

## Highlights

* **Formats**: open ZIP/ZIPX, 7z, RAR, TAR and the compressed files that go
  with it (gz, bz2, xz, zst, lzma, lz, lz4, br, Z), LZH, ARJ, CAB, ISO and UDF
  images, MSI installers, DEB, RPM, CPIO, ALZ, EGG and ZPAQ. Create ZIP, ZIPX,
  7z, TAR, TGZ, TBZ2, TXZ, TZST, GZ, BZ2, XZ, ZST, LZH and self-extracting EXE.
  See [Formats](#formats).
* **Recognised by content**: a RAR named `.zip`, a download without an
  extension, `.jar` / `.apk` / `.docx` / `.cbr` files, and the archive inside
  many `setup.exe` programs all open.
* **Gets out what it can**: one damaged file or a missing volume doesn't stop
  the rest. What failed is listed by name.
* **Encryption**: AES-256 and AES-128 (WinZip format), legacy ZipCrypto, and
  7z AES-256 with optional header encryption ("Encrypt file names"), so file
  *names* stay hidden too.
* **Split volumes**: standard PKZIP split archives (`name.z01 … name.zip`,
  readable by WinZip, WinRAR and 7-Zip) and numbered volumes
  (`name.7z.001 …`, `name.zip.001 …`).
* **Edit archives**: add, delete and rename entries in ZIP, 7z and TAR
  (plain or .gz / .bz2 / .xz / .zst), split volume sets included. ZIP
  entries are raw-copied, never re-compressed; 7z is recompressed with its
  own method, solid mode and encryption. Edit the ZIP comment, or repair a
  damaged ZIP by rebuilding its central directory.
* **Password manager**: an Argon2id + AES-256-GCM vault, plus a ZIP password
  recovery tool that searches the keyspace on all cores.
* **Preview without extracting**: text, rendered Markdown (with a
  Preview/Source switch and clickable links), images, audio, hex and archive
  comments.
* **Explorer-style browsing**: details view plus small to extra large icon
  views with image thumbnails and Ctrl+wheel zoom, folder tree,
  back/forward/up, editable path bar, Sort and View menus, marquee selection,
  real shell file icons, and drag & drop in and out.
* **Windows integration**: context menu ("Add to archive", "Extract here", …),
  file associations, Start menu shortcut, `sz` on `PATH`, AMSI malware
  scanning before extraction, and the "downloaded from the internet" mark
  carried over to extracted files.
* **13 languages built in**: Arabic, Chinese (Simplified and Traditional),
  French, German, Hebrew, Indonesian, Japanese, Korean, Persian, Portuguese,
  Russian and Spanish. The language switches instantly, with no restart, and
  the window mirrors for right-to-left languages. Add your own with a
  `.lang` file. See [langs/README.md](langs/README.md).
* **Everything else**: recent files, find, test, sortable and resizable
  columns, 14 file-name code pages for legacy ZIPs, and a portable mode.

## Requirements

Windows 10 or 11 (x64). The binaries are statically linked apart from system
DLLs.

## Install

### From a release

Run `SuperZip-Setup-<version>.exe`. It installs for the current user into
`%LOCALAPPDATA%\Programs\SuperZip`, so no administrator rights are needed. You
can choose file associations, the context menu, a desktop shortcut and adding
`sz` to `PATH`. Uninstall from **Settings → Apps → Installed apps**.

For a silent install:

```powershell
.\SuperZip-Setup-1.2.0.exe --silent
```

Silent install options: `--dir <folder>`, `--desktop`, `--no-associate`,
`--no-context-menu`, `--no-path`.

### From source

You need [rustup](https://rustup.rs/). The toolchain version is pinned in
`rust-toolchain.toml`, and rustup installs it on first build.

```powershell
.\build.ps1 -Release          # build target\release\*.exe
.\build.ps1 -Release -Test    # build and run the unit tests
.\build.ps1 -Install          # build, then install for the current user
.\build.ps1 -Package          # build dist\SuperZip-Setup-<version>.exe
```

Plain `cargo build --release` and `cargo test` work too.

### Releasing

Releases are built by GitHub Actions ([.github/workflows/release.yml](.github/workflows/release.yml)).
Bump `version` in `Cargo.toml`, commit, then push a matching tag:

```powershell
git tag v1.2.0
git push origin v1.2.0
```

The workflow runs the tests, builds `SuperZip-Setup-<version>.exe` and a
portable zip, and publishes them with SHA-256 checksums as a GitHub Release.
A second job builds the DEB and AppImage on Ubuntu 22.04 and adds them to the
same release.
The release fails if the tag doesn't match the version in `Cargo.toml`.

## Linux

The window and the command line tool also build and run on Linux, packaged as
DEB, RPM or AppImage. The command is `superzip-cli` there, because `sz` already
belongs to `lrzsz`.

```sh
sudo apt install build-essential pkg-config libasound2-dev libgtk-3-dev libxkbcommon-dev
packaging/linux/build.sh                 # deb and AppImage, in dist/
packaging/linux/build.sh rpm             # needs rpmbuild; not tested yet
```

A package needs a glibc at least as new as the one on the machine that built
it, so build releases on the oldest distribution you want to support. The
AppImage also runs the command line tool: `SuperZip-*.AppImage --cli l file.7z`.

Not available on Linux: self-extracting `.exe` creation, the file manager
context menu, dragging files out of the window, system file icons, the
antimalware scan, and following the system light/dark theme.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+O / Ctrl+N | Open an archive / new archive |
| Ctrl+E / Ctrl+T | Extract / test the archive |
| Ctrl+F | Find files |
| Ctrl+I | Antimalware scan |
| Ctrl+R | Refresh |
| Ctrl+L or Alt+D | Type a path |
| Ctrl+Shift+1 / 2 / 3 / 4 | Extra large / large / medium / small icons |
| Ctrl+Shift+6 | Details view |
| Ctrl+mouse wheel | Make icons bigger or smaller |

The full list is under **Help → Keyboard Shortcuts**.

## Command line

```
sz <command> [<switches>...] <archive> [<files>...] [<path_to_extract>]

Commands
  a   Add files to archive (creates it if missing)
  x   eXtract with full paths
  t   Test integrity
  d   Delete files from archive
  c   Create new archive (overwrites)
  e   Extract without directory names
  l   List contents
  v   Verbosely list contents
  rn  Rename a file inside the archive (rn <archive> <old> <new>)

<files> of x and e are names inside the archive: a file, a folder with
everything in it, or a pattern such as *.jpg.

Switches
  -              Stop switch scanning
  -l:<0..9>      Compression level (0 = store, 5 = default, 9 = maximum)
  -m:<method>    Compression method: zip deflate / zopfli,
                 7z lzma2 / ppmd / zstd / brotli / lz4
  -r / -r-       Recurse subdirectories / don't (default)
  -aoa -aos -aou Overwrite all / skip existing / auto-rename
  -sfx[:name]    Create a self-extracting .exe
  -p:<password>  Set password
  -o:<dir>       Target folder
  -y             Assume yes for all prompts
  -fmt:<fmt>     zip, zipx, 7z, tar, tgz, tbz, txz, tzst, gz, bz2, xz, zst, lzh
  -v:<size>      Volume size (1000000, 1440k, 100MB, …)
  -target:auto   Extract to the target path smartly
  -target:name   Extract into an archive-name folder
  -cp:<codepage> File-name code page for legacy ZIPs (auto, 936, 932, 1252, …)
```

Examples:

```powershell
sz c -l:9 -p:secret photos.zip .\photos
sz c -fmt:7z -v:100MB backup.7z .\projects
sz c -m:ppmd -l:9 logs.7z .\logs
sz x backup.7z.001 -o:D:\restore -aoa
sz x photos.rar 2024 *.raw -o:D:\photos
sz t -p:secret photos.zip
sz rn photos.zip "old/name.jpg" "new/name.jpg"
```

The exit code is 1 when anything went wrong, including single files that could
not be read (the others are still extracted).

## Formats

The type is recognised by the contents, whatever the file is called.

| Format | Open / extract | Create | Notes |
| --- | --- | --- | --- |
| ZIP (JAR, APK, DOCX, CBZ, …) | ✅ | ✅ | edit in place, AES, ZipCrypto, ZIP64, comments, split volumes; Deflate or Zopfli |
| ZIPX | ✅ | ✅ | AES-256 with LZMA / BZip2 / Deflate64 / Zstd members |
| 7z | ✅ | ✅ | edit (recompresses), AES-256, header encryption, split volumes; LZMA2, PPMd, Zstandard, Brotli or LZ4 |
| TAR, TGZ, TBZ2, TXZ, TZST | ✅ | ✅ | edit (headers, permissions and links kept) |
| GZ, BZ2, XZ, ZST | ✅ | ✅ | single file; original name restored from the header |
| LZMA, LZ, LZ4, BR, Z | ✅ | ❌ | single file or TAR (`.tar.lz4`, `.tlz`, `.taz`, …) |
| RAR | ✅ | ❌ | versions 1.5 to 7: multi-volume, solid, encrypted (names too), comments; there is no free RAR encoder |
| LZH / LHA | ✅ | ✅ | `-lh5-` (levels 1–6) or `-lh7-` (7–9), Unicode names, CRC checked on extract |
| ARJ | ✅ | ❌ | all methods; not encrypted or multi-volume |
| CAB | ✅ | ❌ | MSZIP and LZX; not Quantum, and one cabinet of a set at a time |
| MSI | ✅ | ❌ | files under the folders they would be installed to, nothing is run |
| ISO, UDF | ✅ | ❌ | ISO 9660, Joliet and Rock Ridge (long names, permissions, symlinks), UDF 1.02 to 2.50, files over 4 GB |
| DEB, RPM, CPIO, AR | ✅ | ❌ | packages show the files they install; `DEBIAN/` holds a DEB's control files |
| EXE | ✅ | ✅ | opens the ZIP, 7z, RAR or CAB inside installers and self-extracting programs; creates ZIP payload + `superzip-sfx.exe` stub, custom title / message / run command |
| Split files (`.001`, `.002`, …) | ✅ | ✅ | any format cut into pieces |
| ALZ | ✅ | ❌ | Store, Deflate, ALZip BZip2, ZipCrypto, split volumes (`.alz`, `.a00`, …) |
| EGG | ✅ | ❌ | Deflate, BZip2, LZMA, solid, split volumes, ZipCrypto / AES / LEA; AZO compression is not supported |
| ZPAQ | ✅ | ❌ | all compression levels; shows the latest version of each file; encrypted archives are not supported |

Not supported yet: WIM, SquashFS, DMG and VHD images, NSIS and Inno Setup
installer scripts, and an auto-updater. See the [Roadmap](#roadmap).

## Roadmap

Planned work and ideas. Contributions are welcome. Open an issue first for
anything large, so we can agree on the approach.

**Translations**
- [x] Ship bundled `.lang` files for common languages (Indonesian, Chinese,
      Japanese, Korean, Spanish, German, French, Portuguese, Russian, …)
- [x] Translation template: a generated `English.lang` listing every
      interface string, so translators know what to translate
- [x] Apply a new language without restarting
- [x] Right-to-left layout for Arabic, Hebrew and Farsi
- [ ] More languages (Italian, Turkish, Polish, Vietnamese, …), and review
      of the bundled translations by native speakers

**Formats**
- [x] Open ALZ and EGG archives
- [x] Open ZPAQ archives
- [x] Create LZH archives
- [x] Rock Ridge extensions for ISO (long names, permissions)
- [x] Offer PPMd, LZ4 and Brotli when creating 7z archives
- [x] Zopfli for maximum-compression ZIP
- [x] Open ARJ, MSI, DEB, RPM, CPIO, UDF, LZMA, LZIP, LZ4, Brotli and `.Z`
- [ ] Open WIM, SquashFS, DMG and VHD images
- [ ] Quantum compression and multi-part sets in CAB
- [ ] AZO compression in EGG archives (proprietary, no open decoder)
- [ ] Encrypted ZPAQ archives

**Archive operations**
- [x] Add, delete and rename entries in 7z and TAR archives
- [x] Edit split ZIP archives
- [ ] Password recovery for 7z and RAR (ZIP only today)
- [ ] Dictionary and mask attacks in password recovery

**Windows integration**
- [ ] Windows 11 modern context menu (top level, not under "Show more options")
- [ ] Auto-updater that checks GitHub Releases
- [ ] ARM64 build
- [ ] Code-signed installer, to avoid SmartScreen warnings
- [ ] Publish to winget and Scoop

**Project**
- [ ] Run `cargo fmt` over the codebase and enforce `fmt` / `clippy` in CI
- [ ] More round-trip tests against archives made by other tools

## Configuration

* Settings are stored in `%APPDATA%\SuperZip\settings.json`. Put a
  `superzip.ini` file next to `superzip.exe` to switch to portable mode, which
  keeps everything in the executable's folder.
* The interface language is set in **Settings → Language**. On first start,
  SuperZip follows the Windows display language when it has a translation for
  it. Extra or corrected translations are `.lang` files in the `langs` folder
  inside the configuration folder. See [langs/README.md](langs/README.md).

## Security notes

* Password-manager vaults use Argon2id (64 MiB, 3 passes) and AES-256-GCM.
* Extraction rejects `..` components, drive letters, Windows device names and
  reserved characters, and uses `\\?\` paths for names longer than 260
  characters.
* A file downloaded from the internet carries a mark that makes Windows warn
  before running it. Files extracted from it, previewed in other apps or
  dragged out get the same mark.
* Damaged and malicious archives are expected: `tests/formats.rs` breaks an
  archive of every format in random ways and checks that reading it ends with
  an error, not a crash.
* With **Check malware before extraction** turned on, the archive is scanned
  through the Windows Antimalware Scan Interface (AMSI) before anything is
  extracted.

## Project layout

```
src/
  engine/        archive backends (one file per format; `members.rs` lists,
                 extracts and tests all formats that only need a reader)
                 plus volume reader, repair and password recovery
  ui/            egui interface: main window, dialogs, settings, password manager
  installer/     per-user setup: registry, shortcuts, setup window
  app.rs         application state and command handling
  model.rs       entries, folder tree, sorting, formatting helpers
  preview.rs     preview loader (text, images, audio, hex)
  markdown.rs    Markdown parser for the preview pane
  settings.rs    persisted settings and portable mode
  i18n/          translations: tr!/trf! lookup, .lang parsing, key
                 extraction, right-to-left shaping and bidi
  theme.rs       palettes, typography, fonts
  platform.rs    Windows integration: system theme, title bar, Recycle Bin
  bin/           superzip (GUI), sz (CLI), superzip-sfx (SFX stub), superzip-setup
langs/           bundled translations and the generated English.lang template
tests/           every format, damage, headless UI, setup and translation tests
tools/           test fixture builders, screenshot helper for docs/img
```

The engine reads metadata first: opening an archive only parses headers, and
each operation opens the file again with a fresh reader. Memory use stays flat
on multi-gigabyte archives. Work runs on a worker thread that reports progress
through atomics, so the UI stays responsive.

## License

SuperZip is free software: you can redistribute it and/or modify it under the
terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later
version. See [LICENSE](LICENSE) for the full text.

SuperZip is distributed in the hope that it will be useful, but WITHOUT ANY
WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A
PARTICULAR PURPOSE.

### Additional permission for UnRAR

RAR extraction uses the [`unrar_sys`](https://crates.io/crates/unrar_sys) crate,
which bundles RARLAB's UnRAR source code. UnRAR is distributed under its own
freeware license, which is not GPL-compatible. As an additional permission
under section 7 of the GNU GPL version 3:

> If you modify this Program, or any covered work, by linking or combining it
> with the UnRAR library (or a modified version of that library), containing
> parts covered by the terms of the UnRAR license, the licensors of this
> Program grant you additional permission to convey the resulting work.

UnRAR itself remains under its own license: it may not be used to develop a
RAR-compatible archiver.
