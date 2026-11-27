# Evidence trail

The reconstruction targeted the shipped old superzip installation at
`C:\Program Files\old superzip` — version **7.23.0.4**, build **47832**
(`old superzip.exe` file version, `VersionNo.ini: BuildNo = 47832`).

The REA native code providers were not usable on the analysis host (Ghidra and
IDA were not configured, Hopper does not run on Windows), so the work relied on
provider-free REA tools plus static byte inspection of the shipped artifacts:

| Evidence | How it was obtained | What it established |
| --- | --- | --- |
| File inventory of `C:\Program Files\old superzip` | filesystem listing | module split: `old superzip.exe` (GUI), `bz.exe` (console), `Arkview.x64.exe` (viewer), `Updater.exe`, `ark.x64.dll` (format engine) |
| `langs\*.lang` (48 files) | shipped text assets | the complete UI surface: 1180 key/value pairs in `English.lang` covering menus, dialogs, settings, error strings and code page names |
| `bz.exe` usage text | console tool banner | the CLI contract: commands `a x t d c e l v rn`, switches `-l: -r -aoa -aos -aou -sfx -p: -o: -y -fmt: -v: -target: -cp: -zopfli` |
| `ark.x64.dll` string table | static extraction | the codec set: `LZMA`, `LZMA2`, `PPMD`, `ZSTD`, `Brotli`, `BZip2`, `Deflate`, `Deflate64`, `7zAES`, plus `Lzma2Enc_*` entry points |
| `ark.x64.dll` format signatures | static extraction | magic values used by the detector (`Rar!`, `7zXZ`, ZIP/7z/ISO headers) and the ISO-2022/ISO-8859 code page names |
| `icons\` directory | shipped assets | the extension list advertised by the shell integration: `001, 7z, alz, bz2, cab, egg, gz, iso, lha, lzh, rar, tar, tbz, tbz2, tgz, xz, zip, zipx, zpaq` |
| `old superzip.exe` strings | static extraction | dialog labels, settings keys and the layout vocabulary ("Extract", "Compress", "Split to volumes", …) |

The reproducible summary of all of the above is kept in
[evidence/old superzip-facts.txt](evidence/old superzip-facts.txt). The original extracted
string dumps are not redistributed because they are Bandisoft's content.

## What each piece drove

* **`English.lang`** is the reason SuperZip's own `.lang` loader speaks the same
  format (`KEY = VALUE`, keyed by the English text). Dropping old superzip language
  files into `langs\` works without conversion; a sample import is documented in
  the README.
* **`bz.exe`'s banner** defines the CLI contract; `sz.exe --help` lists the same
  commands and switches, and each one is implemented with the same semantics
  (including `-target:name` and the `-ao*` overwrite policies).
* **The `ark.x64.dll` codec list** decided the dependency set: `sevenz-rust2`
  (LZMA/LZMA2/PPMd/BZip2/Zstd/Deflate), `zip` (Deflate/Deflate64/BZip2/Zstd/
  LZMA/AES/ZipCrypto), `flate2`, `bzip2`, `xz2`, `zstd`.
* **The icon extension list** is the authoritative answer to "which formats does
  old superzip claim". `KNOWN_EXTENSIONS` in `src/format.rs` mirrors it, and the
  parity matrix marks `alz`, `egg` and `zpaq` as gaps rather than silently
  omitting them.
* **`VersionNo.ini`** pins the comparison target (7.23 build 47832) so the
  matrix in [FEATURE-PARITY.md](FEATURE-PARITY.md) has a fixed reference.

## Verification performed on the reconstruction

Correctness was checked against the real tool rather than assumed:

| Check | Result |
| --- | --- |
| `sz.exe` archive read by `bz.exe l` / `bz.exe t` (ZIP, ZIPX/AES, split ZIP) | ✅ identical entry lists and "All OK" test results |
| Account archives produced by `bz.exe` (7z, 7z+AES) read by `sz.exe l` / `t` | ✅ |
| Split 7z (`name.7z.001…`) produced by `sz.exe`, listed by `bz.exe` | ✅ |
| RAR5 sample extracted by `sz.exe` (15 files, 5.51 MB) | ✅ byte counts match the archive |
| SFX `.exe` produced by `sz.exe`, re-read and extracted by `sz.exe` | ✅ |
| Round-trip suite (`cargo test`) — zip/7z/tar/gz/split/volume reader/settings/model | ✅ 18 tests |
| Timestamps written by `sz.exe`, displayed by `bz.exe l` | ✅ same wall-clock time as the source (folder entries included) |
